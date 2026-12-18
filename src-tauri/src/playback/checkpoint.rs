use crate::settings::atomic_write_bytes;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

#[derive(Deserialize, Serialize, PartialEq, Eq, Hash)]
#[serde(untagged)]
pub enum TrackId {
    Number(i64),
    Key(String),
}

type Entry = (u64, TrackId);

#[derive(Deserialize, Serialize)]
pub struct Queue {
    entries: Vec<Entry>,
    shuffled: Option<Vec<u64>>,
}

#[derive(Deserialize, Serialize)]
struct Credit {
    id: Option<TrackId>,
    name: String,
    #[serde(rename = "picUrl", skip_serializing_if = "Option::is_none")]
    pic_url: Option<String>,
}

#[derive(Deserialize, Serialize)]
struct Track {
    id: TrackId,
    name: String,
    dt: u64,
    #[serde(default)]
    artists: Vec<Credit>,
    album: Option<Credit>,
}

#[derive(Deserialize, Serialize)]
struct Source {
    id: Option<TrackId>,
    #[serde(rename = "type")]
    kind: String,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct State {
    // 队列版本与仓储写入序号独立，旧恢复点从零开始。
    #[serde(default)]
    queue_revision: u64,
    cursor: i64,
    current: Option<u64>,
    track: Option<Track>,
    up_next: Vec<Entry>,
    source: Option<Source>,
    repeat_mode: String,
    reversed: bool,
    volume: f64,
    volume_before_muted: f64,
    personal_fm: bool,
    fm_track: Option<Track>,
    fm_next: Option<Track>,
    position_ms: u64,
    play_when_ready: bool,
    play_id: Option<String>,
    last_scrobbled: Option<String>,
}

#[derive(Serialize)]
pub struct Checkpoint {
    queue: Queue,
    state: State,
}

#[derive(Serialize, Deserialize)]
struct Record<T> {
    version: u32,
    scope: String,
    generation: u64,
    data: T,
}

// 每代由不可变队列和可独立更新的小型播放状态组成，状态文件是提交点。
pub struct Repository {
    dir: PathBuf,
    scope: String,
    generation: u64,
    revision: u64,
    writer_epoch: u64,
}

struct WriterLease {
    owner: Option<String>,
    epoch: u64,
    revision: u64,
}

// WebView 与 JNI 位于同一进程，共享写入权和提交互斥，旧租约无法重新取权。
static WRITERS: OnceLock<Mutex<HashMap<PathBuf, WriterLease>>> = OnceLock::new();

fn writers() -> &'static Mutex<HashMap<PathBuf, WriterLease>> {
    WRITERS.get_or_init(|| Mutex::new(HashMap::new()))
}

fn read<T: serde::de::DeserializeOwned>(
    path: &Path,
    scope: &str,
) -> Result<Option<Record<T>>, String> {
    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("读取播放存档失败: {e}")),
    };
    let Ok(record) = serde_json::from_slice::<Record<T>>(&bytes) else {
        // 更高版本可能已改变 data 结构，不能当损坏文件覆盖。
        #[derive(Deserialize)]
        struct Header {
            version: u32,
        }
        if serde_json::from_slice::<Header>(&bytes).is_ok_and(|h| h.version > 1) {
            return Err("播放存档来自更高版本".into());
        }
        return Ok(None);
    };
    if record.version > 1 {
        return Err("播放存档来自更高版本".into());
    }
    Ok((record.version == 1 && record.scope == scope).then_some(record))
}

const MAX_ENTRY_ID: u64 = (1 << 53) - 2;

impl State {
    fn valid(&self) -> bool {
        self.queue_revision < (1 << 53)
            && matches!(self.repeat_mode.as_str(), "off" | "all" | "one")
            && (0.0..=1.0).contains(&self.volume)
            && (0.0..=1.0).contains(&self.volume_before_muted)
            && self.current.is_some() == self.track.is_some()
            && self
                .current
                .is_none_or(|id| (1..=MAX_ENTRY_ID).contains(&id))
            && self.up_next.iter().all(|(id, _)| Some(*id) != self.current)
    }
}

impl Queue {
    fn valid(&self, state: &State) -> bool {
        let mut ids = HashSet::with_capacity(self.entries.len() + state.up_next.len());
        if !self
            .entries
            .iter()
            .chain(&state.up_next)
            .all(|(id, track)| {
                let valid_track = match track {
                    TrackId::Number(value) => value.unsigned_abs() < (1 << 53),
                    TrackId::Key(value) => !value.is_empty(),
                };
                valid_track && (1..=MAX_ENTRY_ID).contains(id) && ids.insert(*id)
            })
        {
            return false;
        }
        for (id, _) in &state.up_next {
            ids.remove(id);
        }
        if let (Some(id), Some(track)) = (state.current, &state.track) {
            if ids.contains(&id) {
                let anchor = match &self.shuffled {
                    Some(order) => order.get(state.cursor as usize).copied(),
                    None => self.entries.get(state.cursor as usize).map(|entry| entry.0),
                };
                if anchor != Some(id)
                    || !self
                        .entries
                        .iter()
                        .any(|(key, song)| *key == id && *song == track.id)
                {
                    return false;
                }
            }
        }
        self.shuffled
            .as_ref()
            .is_none_or(|order| order.len() == ids.len() && order.iter().all(|id| ids.remove(id)))
    }
}

impl Repository {
    pub fn claim_writer(&mut self, owner: &str, force: bool) -> Result<Option<u64>, String> {
        let mut leases = writers().lock().unwrap();
        let lease = leases.entry(self.dir.clone()).or_insert(WriterLease {
            owner: None,
            epoch: 0,
            revision: 0,
        });
        let replacing_webview = owner.starts_with("webview:")
            && lease.owner.as_deref().is_some_and(|current| current.starts_with("webview:"));
        if lease.owner.as_deref().is_some_and(|current| current != owner) && !force && !replacing_webview {
            return Ok(None);
        }
        if lease.owner.as_deref() != Some(owner) || force {
            lease.epoch = lease.epoch.checked_add(1).ok_or("播放存档写入权代数无效")?;
            lease.owner = Some(owner.to_owned());
            lease.revision = 0;
        }
        self.adopt_writer(lease.epoch)?;
        Ok(Some(lease.epoch))
    }

    #[cfg(any(target_os = "android", test))]
    pub fn release_writer(&self, owner: &str, epoch: u64) -> bool {
        let mut leases = writers().lock().unwrap();
        let Some(lease) = leases.get_mut(&self.dir) else { return false };
        if lease.owner.as_deref() != Some(owner) || lease.epoch != epoch {
            return false;
        }
        lease.owner = None;
        lease.epoch = lease.epoch.saturating_add(1);
        lease.revision = 0;
        true
    }

    pub fn save_owned(
        &mut self, owner: &str, epoch: u64, revision: u64, queue: Option<Queue>, state: State,
    ) -> Result<(), String> {
        let mut leases = writers().lock().unwrap();
        let lease = leases.get_mut(&self.dir).ok_or("STALE_WRITER")?;
        if lease.owner.as_deref() != Some(owner) || lease.epoch != epoch {
            return Err("STALE_WRITER".into());
        }
        if revision <= lease.revision {
            return Err("STALE_REVISION".into());
        }
        self.adopt_writer(epoch)?;
        self.save(revision, queue, state)?;
        lease.revision = revision;
        Ok(())
    }

    fn adopt_writer(&mut self, epoch: u64) -> Result<(), String> {
        if self.writer_epoch != epoch {
            let root = self.dir.parent().ok_or("无效的存档目录")?;
            let (latest, _) = Self::open(root, &self.scope)?;
            self.generation = latest.generation;
            self.revision = 0;
            self.writer_epoch = epoch;
        }
        Ok(())
    }

    pub fn clear(root: &Path) -> std::io::Result<()> {
        let mut leases = writers().lock().unwrap();
        for (_, lease) in leases.iter_mut().filter(|(dir, _)| dir.starts_with(root)) {
            lease.owner = None;
            lease.epoch = lease.epoch.saturating_add(1);
            lease.revision = 0;
        }
        if !root.exists() {
            return Ok(());
        }
        for dir in fs::read_dir(root)? {
            let dir = dir?;
            if !dir.file_type()?.is_dir() || !super::valid_scope(&dir.file_name().to_string_lossy())
            {
                continue;
            }
            for name in [
                "queue-0.json",
                "queue-1.json",
                "state-0.json",
                "state-1.json",
                super::command::STORAGE_FILE_NAME,
            ] {
                if let Err(err) = fs::remove_file(dir.path().join(name)) {
                    if err.kind() != std::io::ErrorKind::NotFound {
                        return Err(err);
                    }
                }
            }
        }
        Ok(())
    }

    pub fn open(root: &Path, scope: &str) -> Result<(Self, Option<Checkpoint>), String> {
        let mut repo = Self {
            dir: root.join(scope),
            scope: scope.to_owned(),
            generation: 0,
            revision: 0,
            writer_epoch: 0,
        };
        let mut states = Vec::new();
        for slot in 0..=1 {
            let path = repo.dir.join(format!("state-{slot}.json"));
            if let Some(record) = read::<State>(&path, scope)? {
                if record.generation % 2 == slot && record.data.valid() {
                    states.push(record);
                }
            }
        }
        states.sort_by_key(|record| std::cmp::Reverse(record.generation));
        for state in states {
            let path = repo
                .dir
                .join(format!("queue-{}.json", state.generation % 2));
            let Some(queue) = read::<Queue>(&path, scope)? else {
                continue;
            };
            if state.generation == queue.generation && queue.data.valid(&state.data) {
                repo.generation = state.generation;
                return Ok((
                    repo,
                    Some(Checkpoint {
                        queue: queue.data,
                        state: state.data,
                    }),
                ));
            }
        }
        Ok((repo, None))
    }

    pub fn save(
        &mut self,
        revision: u64,
        queue: Option<Queue>,
        state: State,
    ) -> Result<(), String> {
        if revision <= self.revision {
            return Err("STALE_REVISION".into());
        }
        if !state.valid() {
            return Err("播放状态无效".into());
        }
        let generation = self
            .generation
            .checked_add(u64::from(queue.is_some()))
            .ok_or("播放存档代数无效")?;
        if generation == 0 {
            return Err("缺少初始播放队列".into());
        }
        if let Some(queue) = queue {
            if !queue.valid(&state) {
                return Err("播放队列条目标识不一致".into());
            }
            self.write("queue", generation, queue)?;
        }
        self.write("state", generation, state)?;
        self.generation = generation;
        self.revision = revision;
        Ok(())
    }

    fn write(&self, name: &str, generation: u64, data: impl Serialize) -> Result<(), String> {
        let record = Record {
            version: 1,
            scope: self.scope.clone(),
            generation,
            data,
        };
        let bytes = serde_json::to_vec(&record).map_err(|e| e.to_string())?;
        let path = self.dir.join(format!("{name}-{}.json", generation % 2));
        atomic_write_bytes(&path, &bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn queue() -> Queue {
        serde_json::from_value(json!({
            "entries": [[1, 42], [2, "local:b"], [3, 42]],
            "shuffled": [2, 3, 1]
        }))
        .unwrap()
    }

    fn state(position: u64) -> State {
        serde_json::from_value(json!({
            "cursor": 1, "current": 3, "upNext": [[4,42]],
            "track": {"id":42,"name":"测试","dt":60000,"url":"temporary"},
            "repeatMode":"all","reversed":false,"volume":0.5,"volumeBeforeMuted":0.7,
            "personalFm":false,"positionMs":position,"playWhenReady":true,
            "playId":"play-2","lastScrobbled":"play-1"
        }))
        .unwrap()
    }

    fn root() -> PathBuf {
        std::env::temp_dir().join(format!("ypm-playback-{:016x}", rand::random::<u64>()))
    }

    #[cfg(windows)]
    #[test]
    fn windows_startup_restores_without_a_webview_and_reset_preserves_other_files() {
        use crate::playback::{profile, Playback};
        let dir = root();
        let (mut repo, _) = Repository::open(&dir, "account-100").unwrap();
        repo.save(1, Some(queue()), state(4321)).unwrap();
        profile::save(&dir, "account-100", "MUSIC_U=fixture").unwrap();
        let playback = Playback::new(dir.clone());
        playback.restore();
        assert_eq!(playback.session.borrow().scope, "account-100");
        let active = playback.repository.lock().unwrap().take().unwrap();
        assert_eq!(active.initial.unwrap().state.position_ms, 4321);
        let user_file = repo.dir.join("my-music.flac");
        fs::write(&user_file, b"sample").unwrap();
        Repository::clear(&dir).unwrap();
        assert!(Repository::open(&dir, "account-100").unwrap().1.is_none());
        assert_eq!(fs::read(user_file).unwrap(), b"sample");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn writer_handoff_rejects_late_saves_and_preserves_the_committed_queue_generation() {
        let dir = root();
        let (mut web, _) = Repository::open(&dir, "guest").unwrap();
        let web_epoch = web.claim_writer("webview:first", false).unwrap().unwrap();
        web.save_owned("webview:first", web_epoch, 1, Some(queue()), state(100)).unwrap();
        let (mut native, _) = Repository::open(&dir, "guest").unwrap();
        let native_epoch = native.claim_writer("native:first", true).unwrap().unwrap();
        native.save_owned("native:first", native_epoch, 1, Some(queue()), state(200)).unwrap();
        assert!(web.save_owned("webview:first", web_epoch, 2, None, state(0)).is_err());
        assert!(!web.release_writer("webview:first", web_epoch));
        assert!(web.claim_writer("webview:first", false).unwrap().is_none());
        assert!(native.release_writer("native:first", native_epoch));
        let new_epoch = web.claim_writer("webview:first", false).unwrap().unwrap();
        assert!(new_epoch > native_epoch);
        web.save_owned("webview:first", new_epoch, 3, None, state(300)).unwrap();
        assert!(native.save_owned("native:first", native_epoch, 2, None, state(0)).is_err());
        let (_, saved) = Repository::open(&dir, "guest").unwrap();
        assert_eq!(saved.unwrap().state.position_ms, 300);
        assert_eq!(web.generation, 2);
        Repository::clear(&dir).unwrap();
        assert!(web.save_owned("webview:first", new_epoch, 4, None, state(0)).is_err());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn shared_queue_contract_round_trips_through_repository() {
        let sample: serde_json::Value = serde_json::from_str(include_str!(
            "../../../contracts/playback/playback-queue.json"
        ))
        .unwrap();
        let dir = root();
        let (mut repo, _) = Repository::open(&dir, "guest").unwrap();
        let queue = serde_json::from_value(sample["queue"].clone()).unwrap();
        let state = serde_json::from_value(sample["state"].clone()).unwrap();
        repo.save(1, Some(queue), state).unwrap();
        let (_, checkpoint) = Repository::open(&dir, "guest").unwrap();
        let restored = serde_json::to_value(checkpoint.unwrap()).unwrap();
        assert_eq!(restored["queue"], sample["queue"]);
        for (key, value) in sample["state"].as_object().unwrap() {
            assert_eq!(&restored["state"][key], value, "{key}");
        }
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn scoped_checkpoint_ignores_late_writes_and_reopens_with_same_entries() {
        let dir = root();
        let (mut repo, initial) = Repository::open(&dir, "account-100").unwrap();
        assert!(initial.is_none());
        repo.save(1, Some(queue()), state(123)).unwrap();
        repo.save(3, None, state(9125)).unwrap();
        assert!(repo.save(2, None, state(0)).is_err());
        assert!(Repository::open(&dir, "account-101").unwrap().1.is_none());
        let (mut reopened, saved) = Repository::open(&dir, "account-100").unwrap();
        let saved = saved.unwrap();
        assert_eq!(saved.state.position_ms, 9125);
        assert_eq!(saved.state.current, Some(3));
        assert_eq!(saved.queue.shuffled.as_deref(), Some(&[2, 3, 1][..]));
        assert_eq!(saved.state.up_next[0].0, 4);
        assert!(!serde_json::to_string(&saved).unwrap().contains("temporary"));
        reopened.save(1, None, state(1500)).unwrap();
        assert_eq!(reopened.generation, 1);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn interrupted_commit_and_corrupt_latest_queue_restore_previous_generation() {
        let dir = root();
        let (mut repo, _) = Repository::open(&dir, "guest").unwrap();
        repo.save(1, Some(queue()), state(500)).unwrap();
        // 第二代状态无法提交，已发布的第一代仍可读取。
        let path = repo.dir.join("state-0.json");
        fs::create_dir(&path).unwrap();
        assert!(repo.save(2, Some(queue()), state(700)).is_err());
        fs::remove_dir(&path).unwrap();
        let (mut retry, saved) = Repository::open(&dir, "guest").unwrap();
        assert_eq!(saved.unwrap().state.position_ms, 500);
        retry.save(1, Some(queue()), state(700)).unwrap();
        fs::write(repo.dir.join("queue-0.json"), b"{").unwrap();
        let (mut recovered, saved) = Repository::open(&dir, "guest").unwrap();
        assert_eq!(saved.unwrap().state.position_ms, 500);
        recovered.save(1, Some(queue()), state(900)).unwrap();
        let (_, saved) = Repository::open(&dir, "guest").unwrap();
        assert_eq!(saved.unwrap().state.position_ms, 900);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn rejects_conflicting_identity_and_protects_newer_format() {
        let dir = root();
        let (mut repo, _) = Repository::open(&dir, "guest").unwrap();
        let mut invalid = queue();
        invalid.shuffled = Some(vec![1, 1, 3]);
        assert!(repo.save(1, Some(invalid), state(0)).is_err());
        let mut bad = state(0);
        bad.up_next[0].0 = 3;
        assert!(repo.save(2, Some(queue()), bad).is_err());
        repo.save(3, Some(queue()), state(0)).unwrap();
        let mut bad = state(100);
        bad.volume = 2.0;
        assert!(repo.save(4, None, bad).is_err());
        let mut bad = state(100);
        bad.current = Some(4);
        assert!(repo.save(5, None, bad).is_err());
        fs::write(
            repo.dir.join("state-0.json"),
            br#"{"version":2,"changed":true}"#,
        )
        .unwrap();
        assert!(Repository::open(&dir, "guest").is_err());
        fs::remove_dir_all(dir).unwrap();
    }
}
