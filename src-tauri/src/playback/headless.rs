//! 不依赖 Activity / Tauri WebView 的无头播放内核（A1 Android Media3 后台服务复用）。
//!
//! 职责边界（ARCHITECTURE.md 第 6.3.2 节）：
//! - 仅基于 `app_data_dir` 初始化配置代理、D1 播放存档仓库（`playback/<scope>`）、本地音乐冷索引与音频缓存；
//! - 支持可取消初始化与会话隔离（换号/登出即时废止在途解析）；
//! - 在 Activity 销毁或锁屏后台切歌时独立完成未缓存曲目的 URL 刷新、缓存命中复用与恢复点落盘。

use super::cache::AudioCache;
use super::checkpoint::{Checkpoint, Queue, Repository, State};
use super::{has_login_cookie, new_token, official_url, valid_scope, Session};
use crate::{download, local_music, net_guard};
use ncm_api_rs::Query;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::fs::{self, File};
use std::future::Future;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::sync::watch;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HeadlessInitResult {
    pub scope: String,
    pub token: String,
    pub authenticated: bool,
    pub checkpoint: Option<Checkpoint>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HeadlessSaveRequest {
    pub token: String,
    pub writer_epoch: u64,
    pub revision: u64,
    pub queue: Option<Queue>,
    pub state: State,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HeadlessResolveRequest {
    pub track_id: String,
    #[serde(default)]
    pub entry_id: Option<u64>,
    #[serde(default)]
    pub include_metadata: bool,
    #[serde(default)]
    pub metadata_only: bool,
    #[serde(default = "default_level")]
    pub level: String,
    #[serde(default = "default_fallback_br")]
    pub fallback_br: String,
    #[serde(default)]
    pub real_ip: Option<String>,
}

fn default_level() -> String {
    "exhigh".to_string()
}

fn default_fallback_br() -> String {
    "320000".to_string()
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HeadlessResolvedTrack {
    pub kind: String, // "local" | "cache" | "remote"
    pub uri: String,
    pub mime: Option<String>,
    pub level: Option<String>,
    pub br: Option<u64>,
    pub expires_at_ms: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub metadata: Option<HeadlessTrackMetadata>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HeadlessTrackMetadata {
    pub entry_id: u64,
    pub track_id: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub cover_url: String,
    pub duration_ms: u64,
}

struct ActiveRepo {
    token: String,
    repo: Repository,
    writer_epoch: Option<u64>,
}

/// 独立于 Tauri `AppHandle` 的无头播放服务核心，可在 Android `MediaSessionService` 冷启动时直接运行。
pub struct HeadlessPlaybackCore {
    data_dir: PathBuf,
    playback_dir: PathBuf,
    cache: Arc<AudioCache>,
    session: watch::Sender<Session>,
    repository: Mutex<Option<ActiveRepo>>,
}

impl HeadlessPlaybackCore {
    pub fn init(
        data_dir: PathBuf,
        scope: String,
        cookie: String,
        cancelled: &AtomicBool,
    ) -> Result<(Self, HeadlessInitResult), String> {
        if cancelled.load(Ordering::Acquire) {
            return Err("INIT_CANCELLED".into());
        }
        let normalized_scope = if valid_scope(&scope) {
            scope
        } else {
            "guest".to_string()
        };
        let effective_cookie = if normalized_scope.starts_with("account-")
            && has_login_cookie(&cookie)
        {
            cookie
        } else {
            String::new()
        };

        let playback_dir = data_dir.join("playback");
        let cache = Arc::new(AudioCache::new(data_dir.join("audio-cache")));
        if cancelled.load(Ordering::Acquire) {
            return Err("INIT_CANCELLED".into());
        }

        let (repo, checkpoint) = Repository::open(&playback_dir, &normalized_scope)?;
        if cancelled.load(Ordering::Acquire) {
            return Err("INIT_CANCELLED".into());
        }

        let token = new_token();
        let authenticated = !effective_cookie.is_empty();
        let (tx, _) = watch::channel(Session {
            token: token.clone(),
            scope: normalized_scope.clone(),
            cookie: effective_cookie,
            ..Session::default()
        });

        let core = Self {
            data_dir,
            playback_dir,
            cache,
            session: tx,
            repository: Mutex::new(Some(ActiveRepo {
                token: token.clone(), repo, writer_epoch: None,
            })),
        };

        Ok((
            core,
            HeadlessInitResult {
                scope: normalized_scope,
                token,
                authenticated,
                checkpoint,
            },
        ))
    }

    pub fn update_session(
        &self,
        scope: String,
        cookie: String,
    ) -> Result<HeadlessInitResult, String> {
        let normalized_scope = if valid_scope(&scope) {
            scope
        } else {
            "guest".to_string()
        };
        let effective_cookie = if normalized_scope.starts_with("account-")
            && has_login_cookie(&cookie)
        {
            cookie
        } else {
            String::new()
        };
        let mut repository = self.repository.lock().unwrap_or_else(|e| e.into_inner());
        let authenticated = !effective_cookie.is_empty();
        let previous = self.session.borrow();
        if previous.scope == normalized_scope && previous.cookie == effective_cookie {
            return Ok(HeadlessInitResult {
                scope: normalized_scope,
                token: previous.token.clone(),
                authenticated,
                checkpoint: None,
            });
        }
        drop(previous);
        if let Some(active) = repository.as_ref() {
            if let Some(epoch) = active.writer_epoch {
                active.repo.release_writer(&active.token, epoch);
            }
        }
        let token = new_token();
        let authenticated = !effective_cookie.is_empty();

        // 先替换会话令牌，使所有在途解析立即感知 STALE_SESSION
        self.session.send_replace(Session {
            token: token.clone(),
            scope: normalized_scope.clone(),
            cookie: effective_cookie,
            ..Session::default()
        });

        let (repo, checkpoint) = Repository::open(&self.playback_dir, &normalized_scope)?;
        *repository = Some(ActiveRepo {
            token: token.clone(), repo, writer_epoch: None,
        });

        Ok(HeadlessInitResult {
            scope: normalized_scope,
            token,
            authenticated,
            checkpoint,
        })
    }

    pub fn load_checkpoint(&self) -> Result<Option<Checkpoint>, String> {
        let scope = self.session.borrow().scope.clone();
        if !valid_scope(&scope) {
            return Ok(None);
        }
        let (_repo, checkpoint) = Repository::open(&self.playback_dir, &scope)?;
        Ok(checkpoint)
    }

    pub fn save_checkpoint(&self, req: HeadlessSaveRequest) -> Result<(), String> {
        let current_token = self.session.borrow().token.clone();
        let mut guard = self.repository.lock().unwrap_or_else(|e| e.into_inner());
        match guard.as_mut() {
            Some(active) if active.token == current_token && req.token == current_token => {
                active.repo.save_owned(&active.token, req.writer_epoch, req.revision, req.queue, req.state)
            }
            _ => Err("STALE_SESSION".into()),
        }
    }

    pub fn checkpoint_writer(&self, token: &str, epoch: Option<u64>) -> Result<Option<u64>, String> {
        let mut repository = self.repository.lock().unwrap_or_else(|e| e.into_inner());
        let current_token = self.session.borrow().token.clone();
        let active = repository.as_mut().filter(|active| active.token == token && token == current_token)
            .ok_or("STALE_SESSION")?;
        if let Some(epoch) = epoch {
            if !active.repo.release_writer(token, epoch) { return Err("STALE_WRITER".into()); }
            active.writer_epoch = None;
            Ok(None)
        } else {
            let epoch = active.repo.claim_writer(token, true)?;
            active.writer_epoch = epoch;
            Ok(epoch)
        }
    }

    /// 独立解析曲目真实播放地址：
    /// 1. `local:*` 直接查本地索引与磁盘可读性；
    /// 2. 在线曲目携带当前档案授权刷新官方地址，优先命中 D1 音频缓存文件，否则校验公网地址后返回流媒体 URL。
    pub async fn resolve_track(
        &self,
        req: HeadlessResolveRequest,
    ) -> Result<HeadlessResolvedTrack, String> {
        let track_id = req.track_id.trim();
        if track_id.is_empty() {
            return Err("INVALID_ARGUMENT".into());
        }

        if track_id.starts_with("local:") {
            let metadata_id = req.entry_id.filter(|_| req.include_metadata);
            if req.metadata_only {
                let metadata = metadata_id.and_then(|id| self.resolve_local_metadata(track_id, id));
                return Ok(HeadlessResolvedTrack {
                    kind: "metadata".into(),
                    uri: String::new(),
                    mime: None,
                    level: None,
                    br: None,
                    expires_at_ms: None,
                    metadata,
                });
            }
            return self.resolve_local_track(track_id, metadata_id);
        }

        let mut session = self.session.subscribe();
        let (token, scope, cookie) = {
            let active = session.borrow();
            if active.token.is_empty() {
                return Err("STALE_SESSION".into());
            }
            if !has_login_cookie(&active.cookie) {
                return Err("AUTH_REQUIRED".into());
            }
            (
                active.token.clone(),
                active.scope.clone(),
                active.cookie.clone(),
            )
        };

        let proxy = read_proxy_from_settings(&self.data_dir);
        if req.metadata_only {
            if !req.include_metadata {
                return Err("INVALID_ARGUMENT".into());
            }
            let Some(entry_id) = req.entry_id else {
                return Err("INVALID_ARGUMENT".into());
            };
            let lookup = self.resolve_remote_metadata(
                track_id,
                entry_id,
                &cookie,
                proxy.as_deref(),
                req.real_ip,
            );
            let metadata = tokio::select! {
                biased;
                _ = session.wait_for(|active| active.token != token) => return Err("STALE_SESSION".into()),
                result = optional_metadata(Duration::from_secs(2), lookup) => result,
            };
            return Ok(HeadlessResolvedTrack {
                kind: "metadata".into(),
                uri: String::new(),
                mime: None,
                level: None,
                br: None,
                expires_at_ms: None,
                metadata,
            });
        }
        let request = official_url(
            track_id,
            &req.level,
            &cookie,
            proxy.as_deref(),
            req.real_ip.clone(),
            Some(&req.fallback_br),
        );

        let metadata_request = async {
            if !req.include_metadata {
                return None;
            }
            let Some(entry_id) = req.entry_id else {
                return None;
            };
            optional_metadata(
                Duration::from_secs(2),
                self.resolve_remote_metadata(
                    track_id,
                    entry_id,
                    &cookie,
                    proxy.as_deref(),
                    req.real_ip.clone(),
                ),
            )
            .await
        };
        let resolve = async {
            let (body, metadata) = tokio::join!(
                tokio::time::timeout(Duration::from_secs(14), request),
                metadata_request
            );
            let body = body.map_err(|_| "SOURCE_TIMEOUT")??;
            let resolved = self.finalize_remote_item(&scope, &body)?;
            Ok::<_, String>(attach_optional_metadata(resolved, metadata))
        };

        let resolved = tokio::select! {
            biased;
            _ = session.wait_for(|active| active.token != token) => return Err("STALE_SESSION".into()),
            result = resolve => result?,
        };
        if session.borrow().token != token {
            return Err("STALE_SESSION".into());
        }
        Ok(resolved)
    }

    async fn resolve_remote_metadata(
        &self,
        track_id: &str,
        entry_id: u64,
        cookie: &str,
        proxy: Option<&str>,
        real_ip: Option<String>,
    ) -> Result<HeadlessTrackMetadata, String> {
        let mut query = Query::new().param("ids", track_id).cookie(cookie);
        query.proxy = proxy.map(String::from);
        query.real_ip = real_ip;
        let response = crate::server::ncm_client()
            .song_detail(&query)
            .await
            .map_err(|_| "METADATA_UNAVAILABLE")?;
        metadata_from_song_detail(&response.body, track_id, entry_id)
            .ok_or_else(|| "METADATA_UNAVAILABLE".into())
    }

    fn resolve_local_metadata(
        &self,
        track_id: &str,
        entry_id: u64,
    ) -> Option<HeadlessTrackMetadata> {
        let entry = local_music::resolve_local_entry_from_dir(&self.data_dir, track_id)?;
        Some(local_metadata_from_entry(&entry, entry_id))
    }

    fn resolve_local_track(
        &self,
        track_id: &str,
        metadata_entry_id: Option<u64>,
    ) -> Result<HeadlessResolvedTrack, String> {
        let entry = local_music::resolve_local_entry_from_dir(&self.data_dir, track_id)
            .ok_or_else(|| "SOURCE_UNAVAILABLE".to_string())?;
        let mut file = File::open(&entry.path).map_err(|err| {
            if err.kind() == std::io::ErrorKind::PermissionDenied {
                "PERMISSION_REVOKED".to_string()
            } else {
                "SOURCE_UNAVAILABLE".to_string()
            }
        })?;
        let mut header = [0u8; 2048];
        let n = file.read(&mut header).unwrap_or(0);
        let mime = download::probe_audio_container(&header[..n])
            .ok()
            .map(|p| p.mime.to_string());
        Ok(HeadlessResolvedTrack {
            kind: "local".into(),
            uri: path_to_file_uri(&entry.path),
            mime,
            level: Some("local".into()),
            br: None,
            expires_at_ms: None,
            metadata: metadata_entry_id.map(|entry_id| local_metadata_from_entry(&entry, entry_id)),
        })
    }

    fn finalize_remote_item(
        &self,
        scope: &str,
        body: &Value,
    ) -> Result<HeadlessResolvedTrack, String> {
        let item = body
            .pointer("/data/0")
            .ok_or_else(|| "SOURCE_UNAVAILABLE".to_string())?;

        if let Some((cached_path, mime)) = self.cache.open_cached_path(scope, item) {
            return Ok(HeadlessResolvedTrack {
                kind: "cache".into(),
                uri: path_to_file_uri(&cached_path),
                mime: Some(mime.to_string()),
                level: item["level"].as_str().map(String::from),
                br: item["br"].as_u64(),
                expires_at_ms: None,
                metadata: None,
            });
        }

        let raw = item["url"]
            .as_str()
            .filter(|s| !s.is_empty())
            .ok_or_else(|| "SOURCE_UNAVAILABLE".to_string())?;
        let url = raw
            .strip_prefix("http://")
            .map_or_else(|| raw.to_owned(), |rest| format!("https://{rest}"));
        net_guard::validate_public_url(&url).map_err(|_| "SOURCE_UNAVAILABLE".to_string())?;

        let expi_secs = item["expi"].as_u64().filter(|n| *n > 0).unwrap_or(900);
        let now_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0);
        let mime = item["type"].as_str().and_then(ext_to_mime).map(String::from);

        Ok(HeadlessResolvedTrack {
            kind: "remote".into(),
            uri: url,
            mime,
            level: item["level"].as_str().map(String::from),
            br: item["br"].as_u64(),
            expires_at_ms: Some(now_ms.saturating_add(expi_secs.saturating_mul(1000))),
            metadata: None,
        })
    }

    pub fn shutdown(&self) {
        self.session.send_replace(Session::default());
        if let Some(active) = self.repository.lock().unwrap_or_else(|e| e.into_inner()).take() {
            if let Some(epoch) = active.writer_epoch {
                active.repo.release_writer(&active.token, epoch);
            }
        }
    }
}

fn read_proxy_from_settings(data_dir: &Path) -> Option<String> {
    let raw = fs::read(data_dir.join("settings.json")).ok()?;
    let json: Value = serde_json::from_slice(&raw).ok()?;
    let proxy = json.get("proxy")?.as_str()?;
    net_guard::sanitize_proxy_url(proxy)
}

async fn optional_metadata<F, T>(timeout: Duration, lookup: F) -> Option<T>
where
    F: Future<Output = Result<T, String>>,
{
    tokio::time::timeout(timeout, lookup)
        .await
        .ok()?
        .ok()
}

fn metadata_from_song_detail(
    body: &Value,
    track_id: &str,
    entry_id: u64,
) -> Option<HeadlessTrackMetadata> {
    let song = body
        .get("songs")?
        .as_array()?
        .iter()
        .find(|song| song.get("id").map(value_as_id) == Some(track_id.to_string()))?;
    let title = song.get("name")?.as_str()?.trim();
    if title.is_empty() {
        return None;
    }
    let artists = song
        .get("ar")
        .or_else(|| song.get("artists"))
        .and_then(Value::as_array)
        .map(|artists| {
            artists
                .iter()
                .filter_map(|artist| artist.get("name").and_then(Value::as_str))
                .map(str::trim)
                .filter(|artist| !artist.is_empty())
                .collect::<Vec<_>>()
                .join(" / ")
        })
        .unwrap_or_default();
    let album = song.get("al").or_else(|| song.get("album"));
    let album_name = album
        .and_then(|album| album.get("name"))
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim()
        .to_owned();
    let cover_url = album
        .and_then(|album| album.get("picUrl"))
        .and_then(Value::as_str)
        .and_then(official_cover_url)
        .unwrap_or_default();
    Some(HeadlessTrackMetadata {
        entry_id,
        track_id: track_id.to_owned(),
        title: title.to_owned(),
        artist: artists,
        album: album_name,
        cover_url,
        duration_ms: song.get("dt").and_then(Value::as_u64).unwrap_or(0),
    })
}

fn value_as_id(value: &Value) -> String {
    value
        .as_str()
        .map(str::to_owned)
        .unwrap_or_else(|| value.to_string())
}

fn official_cover_url(raw: &str) -> Option<String> {
    let mut url = url::Url::parse(raw).ok()?;
    if url.scheme() != "https" {
        return None;
    }
    let host = url.host_str()?;
    let suffix = host.strip_prefix('p')?.split_once('.')?;
    if suffix.0.is_empty()
        || !suffix.0.bytes().all(|byte| byte.is_ascii_digit())
        || suffix.1 != "music.126.net"
    {
        return None;
    }
    url.set_query(None);
    url.set_fragment(None);
    Some(url.to_string())
}

fn local_metadata_from_entry(
    entry: &local_music::LocalTrackEntry,
    entry_id: u64,
) -> HeadlessTrackMetadata {
    HeadlessTrackMetadata {
        entry_id,
        track_id: entry.id.clone(),
        title: entry.title.clone(),
        artist: entry.artist.clone(),
        album: entry.album.clone(),
        cover_url: if entry.has_cover {
            format!("http://127.0.0.1:27232/local/cover?id={}", entry.id)
        } else {
            String::new()
        },
        duration_ms: entry.duration_ms,
    }
}

fn attach_optional_metadata(
    mut resolved: HeadlessResolvedTrack,
    metadata: Option<HeadlessTrackMetadata>,
) -> HeadlessResolvedTrack {
    resolved.metadata = metadata;
    resolved
}

fn path_to_file_uri(path: &Path) -> String {
    url::Url::from_file_path(path)
        .map(|u| u.to_string())
        .unwrap_or_else(|_| format!("file://{}", path.to_string_lossy()))
}

fn ext_to_mime(ext: &str) -> Option<&'static str> {
    match ext.to_ascii_lowercase().as_str() {
        "mp3" => Some("audio/mpeg"),
        "flac" => Some("audio/flac"),
        "m4a" | "mp4" => Some("audio/mp4"),
        "aac" => Some("audio/aac"),
        "ogg" => Some("audio/ogg"),
        "opus" => Some("audio/opus"),
        "wav" => Some("audio/wav"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use md5::{Digest, Md5};
    use serde_json::json;

    fn temp_root() -> PathBuf {
        let dir = std::env::temp_dir().join(format!("ypm-headless-{:016x}", rand::random::<u64>()));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn minimal_wav_bytes() -> Vec<u8> {
        let mut wav = Vec::with_capacity(64);
        wav.extend_from_slice(b"RIFF");
        wav.extend_from_slice(&56u32.to_le_bytes());
        wav.extend_from_slice(b"WAVEfmt ");
        wav.extend_from_slice(&16u32.to_le_bytes());
        wav.extend_from_slice(&1u16.to_le_bytes());
        wav.extend_from_slice(&2u16.to_le_bytes());
        wav.extend_from_slice(&44100u32.to_le_bytes());
        wav.extend_from_slice(&176400u32.to_le_bytes());
        wav.extend_from_slice(&4u16.to_le_bytes());
        wav.extend_from_slice(&16u16.to_le_bytes());
        wav.extend_from_slice(b"data");
        wav.extend_from_slice(&20u32.to_le_bytes());
        wav.extend_from_slice(&[0u8; 20]);
        wav
    }

    #[test]
    fn maps_song_detail_metadata_to_the_queue_track_contract() {
        let body = json!({
            "songs": [{
                "id": 1901371647u64,
                "name": "真实曲名",
                "dt": 201234,
                "ar": [{"name": "歌手甲"}, {"name": "歌手乙"}],
                "al": {
                    "name": "专辑名",
                    "picUrl": "https://p1.music.126.net/cover.jpg?param=512y512"
                }
            }]
        });
        let metadata = metadata_from_song_detail(&body, "1901371647", 7).unwrap();
        let json = serde_json::to_value(metadata).unwrap();
        assert_eq!(json["entryId"], 7);
        assert_eq!(json["trackId"], "1901371647");
        assert_eq!(json["title"], "真实曲名");
        assert_eq!(json["artist"], "歌手甲 / 歌手乙");
        assert_eq!(json["album"], "专辑名");
        assert_eq!(json["coverUrl"], "https://p1.music.126.net/cover.jpg");
        assert_eq!(json["durationMs"], 201234);
        assert!(metadata_from_song_detail(&body, "other-track", 7).is_none());
    }

    #[tokio::test]
    async fn metadata_lookup_failure_keeps_the_resolved_audio_playable() {
        let resolved = HeadlessResolvedTrack {
            kind: "remote".into(),
            uri: "https://audio.example/track.mp3".into(),
            mime: Some("audio/mpeg".into()),
            level: Some("exhigh".into()),
            br: Some(320000),
            expires_at_ms: Some(1_000),
            metadata: None,
        };
        let metadata = optional_metadata(Duration::from_millis(20), async {
            Err::<HeadlessTrackMetadata, String>("METADATA_UNAVAILABLE".into())
        })
        .await;
        let resolved = attach_optional_metadata(resolved, metadata);
        assert_eq!(resolved.uri, "https://audio.example/track.mp3");
        assert!(resolved.metadata.is_none());
    }

    #[tokio::test]
    async fn shutdown_invalidates_the_previous_account_session() {
        let dir = temp_root();
        let (core, _) = HeadlessPlaybackCore::init(
            dir.clone(),
            "account-7".into(),
            "MUSIC_U=fixture".into(),
            &AtomicBool::new(false),
        )
        .unwrap();

        core.shutdown();
        let result = core
            .resolve_track(HeadlessResolveRequest {
                track_id: "1901371647".into(),
                entry_id: None,
                include_metadata: false,
                metadata_only: false,
                level: "exhigh".into(),
                fallback_br: "320000".into(),
                real_ip: None,
            })
            .await;

        assert_eq!(result.unwrap_err(), "STALE_SESSION");
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn reads_local_track_metadata_from_the_persisted_index() {
        let index = json!({
            "version": 2,
            "dirs": ["D:/Music"],
            "tracks": [{
                "id": "local:track-a",
                "path": "D:/Music/track-a.flac",
                "title": "本地曲名",
                "artist": "本地艺人",
                "album": "本地专辑",
                "duration_ms": 99_000,
                "bitrate": 1000,
                "ext": "flac",
                "has_cover": true
            }]
        });
        let dir = temp_root();
        fs::write(
            dir.join("local-music-index.json"),
            serde_json::to_vec(&index).unwrap(),
        )
        .unwrap();
        let entry = local_music::resolve_local_entry_from_dir(&dir, "local:track-a").unwrap();
        let metadata = local_metadata_from_entry(&entry, 71);
        assert_eq!(metadata.entry_id, 71);
        assert_eq!(metadata.title, "本地曲名");
        assert_eq!(metadata.artist, "本地艺人");
        assert_eq!(metadata.album, "本地专辑");
        assert!(metadata.cover_url.contains("/local/cover?id=local:track-a"));
        assert_eq!(metadata.duration_ms, 99_000);

        let mut updated = (*entry).clone();
        updated.path = dir.join("updated.wav");
        updated.title = "增量曲名".into();
        updated.ext = "wav".into();
        fs::write(&updated.path, minimal_wav_bytes()).unwrap();
        let uri = path_to_file_uri(&updated.path);
        local_music::append_test_entry(&dir, updated);
        let (core, _) = HeadlessPlaybackCore::init(
            dir.clone(),
            "guest".into(),
            String::new(),
            &AtomicBool::new(false),
        )
        .unwrap();
        let resolved = core.resolve_local_track("local:track-a", Some(72)).unwrap();
        assert_eq!(resolved.uri, uri);
        assert_eq!(resolved.metadata.unwrap().title, "增量曲名");
        let metadata = core.resolve_local_metadata("local:track-a", 73).unwrap();
        assert_eq!(metadata.title, "增量曲名");
        assert_eq!(metadata.entry_id, 73);
        drop(core);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn stale_native_writer_cannot_overwrite_html_or_another_account() {
        let dir = temp_root();
        let (core, init) = HeadlessPlaybackCore::init(dir.clone(), "guest".into(), "".into(), &AtomicBool::new(false)).unwrap();
        let epoch = core.checkpoint_writer(&init.token, None).unwrap().unwrap();
        let sample: Value = serde_json::from_str(include_str!("../../../contracts/playback/playback-queue.json")).unwrap();
        let request = |revision: u64| -> HeadlessSaveRequest {
            serde_json::from_value(json!({
                "token": init.token, "writerEpoch": epoch, "revision": revision,
                "queue": sample["queue"], "state": sample["state"],
            })).unwrap()
        };
        core.save_checkpoint(request(1)).unwrap();
        let (mut web, _) = Repository::open(&dir.join("playback"), "guest").unwrap();
        let web_epoch = web.claim_writer("webview:new", true).unwrap().unwrap();
        assert_eq!(core.save_checkpoint(request(2)).unwrap_err(), "STALE_WRITER");
        assert!(web_epoch > epoch);
        let next = core.update_session("account-9".into(), "MUSIC_U=fixture".into()).unwrap();
        assert_ne!(next.token, init.token);
        assert_eq!(core.save_checkpoint(request(3)).unwrap_err(), "STALE_SESSION");
        assert!(core.load_checkpoint().unwrap().is_none());
        core.shutdown();
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn headless_init_honors_cancellation_flag() {
        let dir = temp_root();
        let cancelled = AtomicBool::new(true);
        let err = match HeadlessPlaybackCore::init(
            dir.clone(),
            "account-99".into(),
            "MUSIC_U=token-a".into(),
            &cancelled,
        ) {
            Ok(_) => panic!("expected cancelled error"),
            Err(err) => err,
        };
        assert_eq!(err, "INIT_CANCELLED");

        cancelled.store(false, Ordering::Release);
        let (_core, init) = HeadlessPlaybackCore::init(
            dir.clone(),
            "account-99".into(),
            "MUSIC_U=token-a".into(),
            &cancelled,
        )
        .unwrap();
        assert_eq!(init.scope, "account-99");
        assert!(init.authenticated);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn headless_restores_d1_checkpoint_and_resolves_local_and_cached_tracks() {
        let dir = temp_root();
        let cancelled = AtomicBool::new(false);

        // 1. 预置 D1 播放存档（模拟 Activity 销毁前已保存的队列与位置）
        let (mut repo, _) = Repository::open(&dir.join("playback"), "account-7").unwrap();
        let queue: Queue = serde_json::from_value(json!({
            "entries": [[1, "local:demo1"], [2, 1901371647]],
            "shuffled": null
        }))
        .unwrap();
        let state: State = serde_json::from_value(json!({
            "cursor": 0,
            "current": 1,
            "upNext": [],
            "track": { "id": "local:demo1", "name": "Demo WAV", "dt": 120000 },
            "repeatMode": "all",
            "reversed": false,
            "volume": 0.8,
            "volumeBeforeMuted": 0.8,
            "personalFm": false,
            "positionMs": 15400,
            "playWhenReady": true,
            "playId": "p-1",
            "lastScrobbled": null
        }))
        .unwrap();
        repo.save(1, Some(queue), state).unwrap();

        // 2. 预置本地音轨索引与音频文件
        let audio_file = dir.join("demo.wav");
        let wav = minimal_wav_bytes();
        fs::write(&audio_file, &wav).unwrap();
        fs::write(
            dir.join("local-music-index.json"),
            serde_json::to_vec(&json!({
                "version": 2,
                "dirs": [dir.to_string_lossy()],
                "tracks": [{
                    "id": "local:demo1",
                    "path": audio_file,
                    "title": "Demo WAV",
                    "artist": "Test",
                    "album": "Album",
                    "duration_ms": 120000,
                    "bitrate": 1411,
                    "ext": "wav",
                    "has_cover": false,
                    "size": wav.len(),
                    "mtime_secs": 1,
                    "replay_gain_track_db": null,
                    "replay_gain_album_db": null
                }]
            }))
            .unwrap(),
        )
        .unwrap();

        // 3. 预置 D1 AudioCache 命中文件
        let wav_md5: [u8; 16] = Md5::digest(&wav).into();
        let wav_md5_hex = hex::encode(wav_md5);
        let cache_item = json!({
            "id": 1901371647u64,
            "level": "exhigh",
            "br": 320000u64,
            "type": "wav",
            "md5": wav_md5_hex,
            "size": wav.len() as u64,
            "url": "https://m7.music.126.net/example.wav",
            "expi": 1200
        });
        let identity = serde_json::to_vec(&(
            "account-7",
            "netease",
            1901371647u64,
            &cache_item["level"],
            &cache_item["br"],
            "wav",
            wav_md5,
        ))
        .unwrap();
        let cache_key = hex::encode(Md5::digest(identity));
        fs::create_dir_all(dir.join("audio-cache")).unwrap();
        fs::write(dir.join("audio-cache").join(format!("{cache_key}.audio")), &wav).unwrap();

        // 4. 无 Activity 冷启动无头内核，验证恢复点、本地解析与缓存直出
        let (core, init) = HeadlessPlaybackCore::init(
            dir.clone(),
            "account-7".into(),
            "MUSIC_U=valid-cookie".into(),
            &cancelled,
        )
        .unwrap();
        assert!(init.checkpoint.is_some());
        assert!(core.load_checkpoint().unwrap().is_some());

        // 4.5 覆盖无头存档写入与修订号单调保护
        let save_req: HeadlessSaveRequest = serde_json::from_value(json!({
            "token": init.token,
            "writerEpoch": core.checkpoint_writer(&init.token, None).unwrap(),
            "revision": 2,
            "queue": null,
            "state": {
                "cursor": 0,
                "current": 1,
                "upNext": [],
                "track": { "id": "local:demo1", "name": "Demo WAV", "dt": 120000 },
                "repeatMode": "all",
                "reversed": false,
                "volume": 0.8,
                "volumeBeforeMuted": 0.8,
                "personalFm": false,
                "positionMs": 22500,
                "playWhenReady": false,
                "playId": "p-2",
                "lastScrobbled": null
            }
        }))
        .unwrap();
        core.save_checkpoint(save_req).unwrap();
        let reloaded = serde_json::to_value(core.load_checkpoint().unwrap().unwrap()).unwrap();
        assert_eq!(reloaded["state"]["positionMs"], 22500);

        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let local_res = rt
            .block_on(core.resolve_track(HeadlessResolveRequest {
                track_id: "local:demo1".into(),
                entry_id: Some(23),
                include_metadata: true,
                metadata_only: false,
                level: "exhigh".into(),
                fallback_br: "320000".into(),
                real_ip: None,
            }))
            .unwrap();
        assert_eq!(local_res.kind, "local");
        assert!(local_res.uri.starts_with("file://"));
        assert_eq!(local_res.mime.as_deref(), Some("audio/wav"));
        let local_metadata = local_res.metadata.as_ref().unwrap();
        assert_eq!(local_metadata.entry_id, 23);
        assert_eq!(local_metadata.track_id, "local:demo1");
        assert_eq!(local_metadata.title, "Demo WAV");
        assert_eq!(local_metadata.artist, "Test");
        assert_eq!(local_metadata.album, "Album");
        assert_eq!(local_metadata.duration_ms, 120_000);

        let metadata_only = rt
            .block_on(core.resolve_track(HeadlessResolveRequest {
                track_id: "local:demo1".into(),
                entry_id: Some(23),
                include_metadata: true,
                metadata_only: true,
                level: "exhigh".into(),
                fallback_br: "320000".into(),
                real_ip: None,
            }))
            .unwrap();
        assert_eq!(metadata_only.kind, "metadata");
        assert!(metadata_only.uri.is_empty());
        assert_eq!(metadata_only.metadata.unwrap().title, "Demo WAV");

        let cached_res = core
            .finalize_remote_item("account-7", &json!({ "data": [cache_item] }))
            .unwrap();
        assert_eq!(cached_res.kind, "cache");
        assert!(cached_res.uri.ends_with(".audio"));

        // 5. 切回访客/退出登录后拒绝在线解析，并撤销原会话
        let guest = core.update_session("guest".into(), String::new()).unwrap();
        assert!(!guest.authenticated);
        let auth_err = rt
            .block_on(core.resolve_track(HeadlessResolveRequest {
                track_id: "1901371647".into(),
                entry_id: None,
                include_metadata: false,
                metadata_only: false,
                level: "exhigh".into(),
                fallback_br: "320000".into(),
                real_ip: None,
            }))
            .unwrap_err();
        assert_eq!(auth_err, "AUTH_REQUIRED");

        core.shutdown();
        let _ = fs::remove_dir_all(dir);
    }
}
