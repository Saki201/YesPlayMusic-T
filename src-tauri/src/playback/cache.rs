use super::Session;
use crate::{download, net_guard};
use axum::body::Bytes;
use md5::{Digest, Md5};
use serde::Serialize;
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::{self, Read, Seek, Write};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::SystemTime;
use tokio::sync::{mpsc, watch};

const MAX_FILE_BYTES: u64 = 100 * 1024 * 1024;

// 只有官方解析成功且带完整校验信息的媒体才能获得缓存引用。
#[derive(Clone)]
pub(crate) struct Media {
    session: watch::Receiver<Session>,
    token: String,
    key: String,
    digest: [u8; 16],
    pub size: u64,
    upstream_etag: Arc<Mutex<Option<String>>>,
}

fn compute_cache_identity(scope: &str, item: &Value) -> Option<(String, [u8; 16], u64)> {
    let size = item["size"].as_u64()?;
    let privilege = &item["freeTrialPrivilege"];
    if !(1..=MAX_FILE_BYTES).contains(&size)
        || !item["freeTrialInfo"].is_null()
        || privilege["resConsumable"] == true
        || privilege["userConsumable"] == true
    {
        return None;
    }
    let mut digest = [0; 16];
    hex::decode_to_slice(item["md5"].as_str()?, &mut digest).ok()?;
    let identity = serde_json::to_vec(&(
        scope,
        "netease",
        item["id"].as_u64()?,
        &item["level"],
        &item["br"],
        item["type"].as_str()?,
        digest,
    ))
    .ok()?;
    Some((hex::encode(Md5::digest(identity)), digest, size))
}

impl Media {
    fn from_item(session: &watch::Receiver<Session>, item: &Value) -> Option<Self> {
        let active = session.borrow();
        let (key, digest, size) = compute_cache_identity(&active.scope, item)?;
        Some(Self {
            token: active.token.clone(),
            session: session.clone(),
            key,
            size,
            digest,
            upstream_etag: Arc::new(Mutex::new(None)),
        })
    }

    pub fn etag(&self) -> String {
        format!("\"ypm-{}-{}\"", hex::encode(self.digest), self.size)
    }

    pub fn upstream_etag(&self) -> Option<String> {
        self.upstream_etag.lock().unwrap().clone()
    }

    pub fn observe_upstream_etag(&self, value: Option<&str>) -> bool {
        let mut stored = self.upstream_etag.lock().unwrap();
        let strong = value.filter(|tag| download::is_strong_etag(tag));
        if let Some(expected) = stored.as_deref() {
            return strong == Some(expected);
        }
        *stored = strong.map(str::to_owned);
        true
    }

    pub fn active(&self) -> bool {
        self.session.borrow().token == self.token
    }

    pub async fn wait_inactive(&self) {
        let mut session = self.session.clone();
        let token = self.token.clone();
        let _ = session.wait_for(|active| active.token != token).await;
    }
}

#[cfg(test)]
pub(crate) struct SessionTestControl(watch::Sender<Session>);

#[cfg(test)]
impl SessionTestControl {
    pub(crate) fn revoke(&self) {
        self.0.send_modify(|session| session.token = "revoked-test-session".into());
    }
}

#[cfg(test)]
pub(crate) fn proxy_fixture(
    root: PathBuf,
    audio: &[u8],
) -> (AudioCache, Media, SessionTestControl) {
    let cache = AudioCache::new(root);
    cache.configure(true, 1024 * 1024, false).unwrap();
    let (sender, session) = watch::channel(Session {
        token: "proxy-test".into(),
        scope: "account-proxy-test".into(),
        ..Session::default()
    });
    let media = Media::from_item(&session, &serde_json::json!({
        "id": 123, "type": "flac", "level": "standard", "size": audio.len(),
        "md5": hex::encode(Md5::digest(audio))
    })).unwrap();
    (cache, media, SessionTestControl(sender))
}

pub(super) fn attach(session: &watch::Receiver<Session>, item: &mut Value) {
    let Some(media) = Media::from_item(session, item) else {
        return;
    };
    let Some(raw) = item["url"].as_str() else {
        return;
    };
    let url = raw
        .strip_prefix("http://")
        .map_or_else(|| raw.to_owned(), |rest| format!("https://{rest}"));
    if net_guard::validate_public_url(&url).is_err() {
        return;
    }
    let token = net_guard::register_audio_grant_with_proxy(
        url,
        Vec::new(),
        net_guard::AudioProxyRoute::Playback(media),
    );
    item["url"] = Value::String(format!("/audio-proxy?token={token}"));
    let ttl = net_guard::AUDIO_TOKEN_TTL.as_secs();
    let upstream = item["expi"].as_u64().filter(|n| *n > 0).unwrap_or(ttl);
    item["expi"] = upstream.min(ttl).into();
    item["nativeCache"] = Value::String(token);
}

#[derive(Default, Serialize)]
pub struct Totals {
    bytes: u64,
    length: usize,
}

struct Entry {
    size: u64,
    accessed: SystemTime,
}

#[derive(Default)]
struct Index {
    files: HashMap<String, Entry>,
    writing: HashSet<String>,
    bytes: u64,
    generation: u64,
    limit: u64,
    enabled: bool,
    loaded: bool,
}

pub struct AudioCache {
    root: PathBuf,
    index: Mutex<Index>,
}

impl AudioCache {
    pub fn new(root: PathBuf) -> Self {
        Self {
            root,
            index: Mutex::default(),
        }
    }

    // 首次播放或配置时共用同一次扫描。前端同步剩余额度之前允许读，暂停写。
    fn loaded_index(&self) -> io::Result<MutexGuard<'_, Index>> {
        let mut index = self.index.lock().unwrap();
        if index.loaded {
            return Ok(index);
        }
        fs::create_dir_all(&self.root)?;
        for file in fs::read_dir(&self.root)?.flatten() {
            let path = file.path();
            let Some(key) = path.file_stem().and_then(|s| s.to_str()) else {
                continue;
            };
            if key.len() != 32 || !key.bytes().all(|b| b.is_ascii_hexdigit()) {
                continue;
            }
            let Ok(meta) = fs::symlink_metadata(&path) else {
                continue;
            };
            if !meta.is_file() {
                continue;
            }
            match path.extension().and_then(|s| s.to_str()) {
                Some("part") => {
                    let _ = fs::remove_file(path);
                }
                Some("audio") => {
                    index.bytes += meta.len();
                    index.files.insert(
                        key.into(),
                        Entry {
                            size: meta.len(),
                            accessed: meta.modified().unwrap_or(SystemTime::UNIX_EPOCH),
                        },
                    );
                }
                _ => {}
            }
        }
        index.loaded = true;
        Ok(index)
    }

    fn remove(&self, index: &mut Index, key: &str) -> io::Result<()> {
        if let Err(err) = fs::remove_file(self.root.join(format!("{key}.audio"))) {
            if err.kind() != io::ErrorKind::NotFound {
                return Err(err);
            }
        }
        if let Some(entry) = index.files.remove(key) {
            index.bytes -= entry.size;
        }
        Ok(())
    }

    fn trim(&self, index: &mut Index, limit: u64) -> io::Result<()> {
        if index.bytes <= limit {
            return Ok(());
        }
        let mut oldest: Vec<_> = index
            .files
            .iter()
            .map(|(key, entry)| (entry.accessed, key.clone()))
            .collect();
        oldest.sort_unstable();
        for (_, key) in oldest {
            self.remove(index, &key)?;
            if index.bytes <= limit {
                break;
            }
        }
        Ok(())
    }

    fn configure(&self, enabled: bool, limit: u64, clear: bool) -> io::Result<Totals> {
        let mut index = self.loaded_index()?;
        if clear || !enabled {
            index.generation += 1;
        }
        index.limit = limit;
        index.enabled = enabled;
        self.trim(&mut index, if clear { 0 } else { limit })?;
        Ok(Totals {
            bytes: index.bytes,
            length: index.files.len(),
        })
    }

    // 打开的文件句柄由本地 Range 流持有，清理索引不会打断正在读取的流。
    #[cfg(test)]
    pub(crate) fn set_test_enabled(&self, enabled: bool) {
        self.configure(enabled, 1024 * 1024, false).unwrap();
    }

    pub fn open(&self, media: &Media) -> Option<(File, &'static str)> {
        let mut index = self.loaded_index().ok()?;
        let entry = index.files.get_mut(&media.key)?;
        let read = || {
            let path = self.root.join(format!("{}.audio", media.key));
            let meta = fs::symlink_metadata(&path).ok()?;
            if !meta.is_file() || meta.len() != media.size {
                return None;
            }
            let mut file = File::open(path).ok()?;
            let mut header = [0; 2048];
            let n = file.read(&mut header).ok()?;
            let mime = download::probe_audio_container(&header[..n]).ok()?.mime;
            file.rewind().ok()?;
            Some((file, mime))
        };
        let result = read();
        if result.is_some() {
            entry.accessed = SystemTime::now();
        } else {
            let _ = self.remove(&mut index, &media.key);
        }
        result
    }

    /// 供无头媒体服务直接复用已提交的本地缓存音频文件（校验大小与容器头后返回真实磁盘路径）。
    #[cfg(any(target_os = "android", test))]
    pub fn open_cached_path(&self, scope: &str, item: &Value) -> Option<(PathBuf, &'static str)> {
        let (key, _digest, size) = compute_cache_identity(scope, item)?;
        let mut index = self.loaded_index().ok()?;
        let entry = index.files.get_mut(&key)?;
        let path = self.root.join(format!("{key}.audio"));
        let verified = (|| {
            let meta = fs::symlink_metadata(&path).ok()?;
            if !meta.is_file() || meta.len() != size {
                return None;
            }
            let mut file = File::open(&path).ok()?;
            let mut header = [0; 2048];
            let n = file.read(&mut header).ok()?;
            let mime = download::probe_audio_container(&header[..n]).ok()?.mime;
            Some((path.clone(), mime))
        })();
        if verified.is_some() {
            entry.accessed = SystemTime::now();
        } else {
            let _ = self.remove(&mut index, &key);
        }
        verified
    }

    // 仅在解码器报告异常时校验整首，正常定位只读取文件头。
    fn discard_corrupt(&self, media: &Media) -> bool {
        let Some((mut file, _)) = self.open(media) else {
            return false;
        };
        let Ok(actual) = download::file_md5_stream(&mut file) else {
            return false;
        };
        if actual == hex::encode(media.digest) || !media.active() {
            return false;
        }
        drop(file);
        self.remove(&mut self.index.lock().unwrap(), &media.key)
            .is_ok()
    }

    fn reserve_write(&self, media: &Media) -> io::Result<Option<u64>> {
        let mut index = self.loaded_index()?;
        if !index.enabled
            || index.writing.len() >= 2
            || media.size > index.limit
            || index.files.contains_key(&media.key)
            || !index.writing.insert(media.key.clone())
        {
            return Ok(None);
        }
        Ok(Some(index.generation))
    }

    fn write_reserved(
        &self,
        media: &Media,
        mut rx: mpsc::Receiver<Bytes>,
        generation: u64,
    ) -> io::Result<()> {
        let temp = self.root.join(format!("{}.part", media.key));
        let result = (|| {
            let mut file = File::create_new(&temp)?;
            let mut digest = Md5::new();
            let mut size = 0;
            while let Some(chunk) = rx.blocking_recv() {
                size += chunk.len() as u64;
                if size > media.size || !media.active() {
                    return Ok(());
                }
                file.write_all(&chunk)?;
                digest.update(&chunk);
            }
            if size != media.size || digest.finalize()[..] != media.digest {
                return Ok(());
            }
            drop(file);
            let mut index = self.index.lock().unwrap();
            if generation != index.generation || !media.active() || size > index.limit {
                return Ok(());
            }
            let remaining = index.limit - size;
            self.trim(&mut index, remaining)?;
            fs::rename(&temp, self.root.join(format!("{}.audio", media.key)))?;
            index.files.insert(
                media.key.clone(),
                Entry {
                    size,
                    accessed: SystemTime::now(),
                },
            );
            index.bytes += size;
            Ok(())
        })();
        let _ = fs::remove_file(temp);
        self.index.lock().unwrap().writing.remove(&media.key);
        result
    }

    #[cfg(test)]
    fn write(&self, media: &Media, rx: mpsc::Receiver<Bytes>) -> io::Result<()> {
        let Some(generation) = self.reserve_write(media)? else {
            return Ok(());
        };
        self.write_reserved(media, rx, generation)
    }

    pub fn capture(self: Arc<Self>, media: Media) -> Option<mpsc::Sender<Bytes>> {
        let generation = match self.reserve_write(&media) {
            Ok(Some(generation)) => generation,
            Ok(None) => return None,
            Err(error) => {
                eprintln!("[播放] 缓存未启动: {}", error.kind());
                return None;
            }
        };
        let (tx, rx) = mpsc::channel(32);
        tokio::task::spawn_blocking(move || {
            if let Err(error) = self.write_reserved(&media, rx, generation) {
                eprintln!("[播放] 缓存未写入: {}", error.kind());
            }
        });
        Some(tx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const AUDIO: &[u8] = b"RIFF0000WAVEfmt 0123456789";

    fn fixture() -> (AudioCache, watch::Sender<Session>, Media) {
        let root = std::env::temp_dir().join(format!("ypm-cache-{:016x}", rand::random::<u64>()));
        let cache = AudioCache::new(root);
        cache.configure(true, 1024, false).unwrap();
        let (tx, rx) = watch::channel(Session {
            token: "first".into(),
            scope: "account-7".into(),
            ..Session::default()
        });
        let media = Media::from_item(
            &rx,
            &json!({
                "id": 123, "type": "wav", "level": "standard",
                "size": AUDIO.len(), "md5": hex::encode(Md5::digest(AUDIO))
            }),
        )
        .unwrap();
        (cache, tx, media)
    }

    fn store(cache: &AudioCache, media: &Media, audio: &'static [u8]) {
        let (tx, rx) = mpsc::channel(2);
        tx.try_send(Bytes::from_static(&audio[..8])).unwrap();
        tx.try_send(Bytes::from_static(&audio[8..])).unwrap();
        drop(tx);
        cache.write(media, rx).unwrap();
    }

    #[test]
    fn capture_reserves_enabled_state_and_generation_before_spawning_writer() {
        let (cache, _session, media) = fixture();
        let cache = Arc::new(cache);
        cache.set_test_enabled(false);
        assert!(cache.clone().capture(media.clone()).is_none());

        cache.set_test_enabled(true);
        let generation = cache.reserve_write(&media).unwrap().unwrap();
        cache.set_test_enabled(false);
        cache.set_test_enabled(true);
        let (tx, rx) = mpsc::channel(2);
        tx.try_send(Bytes::from_static(AUDIO)).unwrap();
        drop(tx);
        cache.write_reserved(&media, rx, generation).unwrap();

        assert!(cache.open(&media).is_none());
        assert!(cache.index.lock().unwrap().writing.is_empty());
        fs::remove_dir_all(cache.root.clone()).unwrap();
    }

    #[test]
    fn proxy_lifetime_obeys_both_grant_and_upstream_expiry() {
        let (_tx, session) = watch::channel(Session::default());
        let ttl = net_guard::AUDIO_TOKEN_TTL.as_secs();
        for (upstream, expected) in [
            (None, ttl),
            (Some(0), ttl),
            (Some(ttl + 60), ttl),
            (Some(30), 30),
        ] {
            let mut item = json!({
                "id": 123, "type": "wav", "size": AUDIO.len(),
                "md5": hex::encode(Md5::digest(AUDIO)),
                "url": "https://example.com/song.wav", "expi": upstream
            });
            attach(&session, &mut item);
            assert_eq!(item["expi"], expected);
            assert_eq!(
                item["url"],
                format!(
                    "/audio-proxy?token={}",
                    item["nativeCache"].as_str().unwrap()
                )
            );
        }
    }

    #[test]
    fn only_commits_complete_matching_audio_and_reopens_after_restart() {
        let (cache, _session, media) = fixture();
        store(&cache, &media, &AUDIO[..12]);
        store(&cache, &media, b"RIFF0000WAVEfmt 0123456780");
        assert_eq!(fs::read_dir(&cache.root).unwrap().count(), 0);
        store(&cache, &media, AUDIO);
        let restarted = AudioCache::new(cache.root.clone());
        let (mut file, mime) = restarted.open(&media).unwrap();
        let stats = restarted.configure(true, 1024, false).unwrap();
        assert_eq!((stats.bytes, stats.length), (AUDIO.len() as u64, 1));
        assert_eq!(mime, "audio/wav");
        assert_eq!(restarted.configure(true, 1, false).unwrap().bytes, 0);
        let mut data = Vec::new();
        file.read_to_end(&mut data).unwrap();
        assert_eq!(data, AUDIO);
        drop(file);
        fs::remove_dir_all(cache.root).unwrap();
    }

    #[test]
    fn account_change_invalidates_grant_and_trial_is_never_cached() {
        let (cache, session, first) = fixture();
        session.send_replace(Session {
            token: "second".into(),
            scope: "account-8".into(),
            ..Session::default()
        });
        assert!(!first.active());
        store(&cache, &first, AUDIO);
        assert!(cache.open(&first).is_none());
        let mut item = json!({
            "id": 123, "type": "wav", "level": "standard",
            "size": AUDIO.len(), "md5": hex::encode(Md5::digest(AUDIO))
        });
        let second = Media::from_item(&session.subscribe(), &item).unwrap();
        assert_ne!(first.key, second.key);
        item["freeTrialInfo"] = json!({"start":0, "end":30});
        assert!(Media::from_item(&session.subscribe(), &item).is_none());
        store(&cache, &second, AUDIO);
        let path = cache.root.join(format!("{}.audio", second.key));
        assert!(!cache.discard_corrupt(&second));
        fs::write(&path, b"RIFF0000WAVEfmt 0123456780").unwrap();
        assert!(cache.discard_corrupt(&second));
        assert!(!path.exists());
        store(&cache, &second, AUDIO);
        fs::write(&path, b"RIFF").unwrap();
        assert!(cache.open(&second).is_none());
        assert!(!path.exists());
        fs::remove_dir_all(cache.root).unwrap();
    }
}

#[tauri::command]
pub async fn playback_cache_verify(
    cache: tauri::State<'_, Arc<AudioCache>>,
    grant: String,
) -> Result<bool, String> {
    let Some(net_guard::AudioProxyRoute::Playback(media)) =
        net_guard::lookup_audio_grant(&grant).map(|g| g.proxy)
    else {
        return Ok(false);
    };
    let cache = cache.inner().clone();
    tokio::task::spawn_blocking(move || media.active() && cache.discard_corrupt(&media))
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn playback_cache(
    cache: tauri::State<'_, Arc<AudioCache>>,
    enabled: bool,
    limit_bytes: Option<u64>,
    clear: bool,
) -> Result<Totals, String> {
    let cache = cache.inner().clone();
    tokio::task::spawn_blocking(move || {
        cache.configure(enabled, limit_bytes.unwrap_or(u64::MAX), clear)
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| e.to_string())
}
