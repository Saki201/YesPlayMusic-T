pub mod cache;
mod checkpoint;
pub mod command;
#[cfg(any(target_os = "android", test))]
pub mod headless;
#[cfg(windows)]
mod profile;
pub(crate) mod projection;

use crate::{download, settings};
use checkpoint::{Checkpoint, Queue, Repository, State};
use ncm_api_rs::Query;
use rand::RngCore;
use serde::Serialize;
use serde_json::Value;
use std::{path::PathBuf, sync::Mutex};
use tauri::{AppHandle, Manager};
use tokio::sync::watch;

#[derive(Default)]
struct Session {
    token: String,
    scope: String,
    cookie: String,
    projection: Mutex<projection::ProjectionCursor>,
}

pub struct Playback {
    root: PathBuf,
    session: watch::Sender<Session>,
    repository: Mutex<Option<Active>>,
    command_results: Mutex<command::CommandResultStore>,
    opening: tokio::sync::Mutex<()>,
}

struct Active {
    token: String,
    repo: Repository,
    initial: Option<Checkpoint>,
    writer: String,
}

fn new_token() -> String {
    let mut nonce = [0; 16];
    rand::thread_rng().fill_bytes(&mut nonce);
    hex::encode(nonce)
}

impl Playback {
    pub(crate) fn new(root: PathBuf) -> Self {
        Self {
            root,
            session: watch::channel(Session::default()).0,
            repository: Mutex::new(None),
            command_results: Mutex::new(command::CommandResultStore::in_memory()),
            opening: tokio::sync::Mutex::new(()),
        }
    }

    pub(crate) fn bind_command_results(&self, scope: &str) {
        if !valid_scope(scope) {
            return;
        }
        let now = command::now_ms();
        let mut store = self
            .command_results
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if store.scope() == Some(scope) {
            store.prune(now);
            return;
        }
        *store = command::CommandResultStore::load_or_empty(&self.root, scope, now);
    }

    pub(crate) fn clear_command_results_scope(&self) {
        let mut store = self
            .command_results
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        *store = command::CommandResultStore::in_memory();
    }

    // 在同一把锁下核对档案和令牌，切换账号时旧写入只能落在原档案。
    fn command_store(
        &self,
        token: Option<&str>,
        exact_query: bool,
    ) -> Result<std::sync::MutexGuard<'_, command::CommandResultStore>, String> {
        let store = self
            .command_results
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let active = self.session.borrow();
        if active.token.is_empty()
            || store.scope() != Some(active.scope.as_str())
            || (!exact_query && token.is_none())
            || token.is_some_and(|token| token != active.token)
        {
            return Err("STALE_SESSION".into());
        }
        Ok(store)
    }

    pub(crate) fn record_command_result(
        &self,
        req: command::RecordCommandRequest,
    ) -> Result<command::CommandResult, String> {
        self.command_store(req.token.as_deref(), false)?
            .record(&req, command::now_ms())
    }

    pub(crate) fn get_command_result(
        &self,
        req: command::QueryCommandRequest,
    ) -> Result<Option<command::StoredCommandRecord>, String> {
        let mut store = self.command_store(req.token.as_deref(), true)?;
        Ok(store.query(
            &req.session_id,
            &req.client_id,
            &req.command_id,
            command::now_ms(),
        ))
    }

    pub(crate) fn list_command_results(
        &self,
        req: command::ListCommandsRequest,
    ) -> Result<Vec<command::StoredCommandRecord>, String> {
        let mut store = self.command_store(req.token.as_deref(), false)?;
        Ok(store.list(
            req.session_id.as_deref(),
            req.client_id.as_deref(),
            req.limit,
            command::now_ms(),
        ))
    }

    pub(crate) fn clear_command_results(
        &self,
        req: command::ClearCommandsRequest,
    ) -> Result<usize, String> {
        self.command_store(req.token.as_deref(), false)?
            .clear(req.session_id.as_deref())
    }

    #[cfg(test)]
    pub(crate) fn set_session_for_test(&self, token: &str, scope: &str) {
        self.session.send_replace(Session {
            token: token.to_owned(),
            scope: scope.to_owned(),
            cookie: String::new(),
            projection: Mutex::default(),
        });
        if scope.is_empty() {
            self.clear_command_results_scope();
        } else {
            self.bind_command_results(scope);
        }
    }

    // 在 WebView 就绪前恢复授权与队列。首次前端连接直接取走已解析的恢复点。
    #[cfg(windows)]
    fn restore(&self) {
        let _opening = self.opening.blocking_lock();
        if !self.session.borrow().token.is_empty() {
            return;
        }
        let Some((scope, cookie)) = profile::load(&self.root) else {
            return;
        };
        let Ok((repo, initial)) = Repository::open(&self.root, &scope) else {
            return;
        };
        let token = new_token();
        let writer = format!("webview:{token}");
        *self.repository.lock().unwrap() = Some(Active {
            token: token.clone(),
            repo,
            initial,
            writer,
        });
        self.session.send_replace(Session {
            token,
            scope: scope.clone(),
            cookie,
            projection: Mutex::default(),
        });
        self.bind_command_results(&scope);
    }
}

pub fn init(app: &AppHandle) {
    let dir = settings::app_data_dir(app);
    app.manage(Playback::new(dir.join("playback")));
    app.manage(std::sync::Arc::new(cache::AudioCache::new(
        dir.join("audio-cache"),
    )));
    #[cfg(windows)]
    {
        let handle = app.clone();
        tauri::async_runtime::spawn_blocking(move || handle.state::<Playback>().restore());
    }
}

fn valid_scope(scope: &str) -> bool {
    if scope == "guest" {
        return true;
    }
    let Some((kind, id)) = scope.split_once('-') else {
        return false;
    };
    matches!(kind, "account" | "username")
        && !id.is_empty()
        && id.len() <= 20
        && id.bytes().all(|b| b.is_ascii_digit())
}

pub fn current_cookie(app: &AppHandle) -> String {
    app.state::<Playback>().session.borrow().cookie.clone()
}

pub(crate) fn has_login_cookie(cookie: &str) -> bool {
    cookie.split(';').any(|pair| {
        pair.split_once('=')
            .is_some_and(|(key, value)| key.trim() == "MUSIC_U" && !value.trim().is_empty())
    })
}

#[tauri::command]
pub async fn playback_refresh(app: AppHandle, token: String, cookie: String) -> Result<(), String> {
    let playback = app.state::<Playback>();
    let _opening = playback.opening.lock().await;
    {
        let active = playback.session.borrow();
        if active.token != token || !active.scope.starts_with("account-") {
            return Err("STALE_SESSION".into());
        }
        if active.cookie == cookie {
            return Ok(());
        }
    }
    #[cfg(windows)]
    {
        let root = playback.root.clone();
        let scope = playback.session.borrow().scope.clone();
        let new_cookie = cookie.clone();
        tokio::task::spawn_blocking(move || profile::save(&root, &scope, &new_cookie))
            .await
            .map_err(|e| e.to_string())??;
    }
    playback
        .session
        .send_modify(|session| session.cookie = cookie);
    Ok(())
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Opened {
    token: String,
    #[serde(rename = "writerEpoch")]
    writer_epoch: Option<u64>,
    checkpoint: Option<Checkpoint>,
}

#[tauri::command]
pub async fn playback_open(
    app: AppHandle,
    scope: String,
    cookie: Option<String>,
) -> Result<Opened, String> {
    if !valid_scope(&scope) {
        return Err("无效的播放档案".into());
    }
    let playback = app.state::<Playback>();
    let _opening = playback.opening.lock().await;
    let cookie = cookie
        .filter(|_| scope.starts_with("account-"))
        .unwrap_or_default();
    let switching = {
        let old = playback.session.borrow();
        !old.scope.is_empty() && old.scope != scope
    };
    if switching {
        // 下载暂停或新档案读取失败时，旧解析请求与命令结果缓存也必须立即失效。
        playback.session.send_replace(Session::default());
        playback.clear_command_results_scope();
        let paused = download::download_pause_all(app.clone()).await;
        #[cfg(windows)]
        {
            let root = playback.root.clone();
            tokio::task::spawn_blocking(move || profile::revoke(&root))
                .await
                .map_err(|e| e.to_string())??;
        }
        paused?;
    }
    let handle = app.clone();
    tokio::task::spawn_blocking(move || {
        let service = handle.state::<Playback>();
        let mut active = service.repository.lock().unwrap();
        let token = new_token();
        let writer = format!("webview:{token}");
        // 获得新写入租约后才能发布令牌。打开失败时保留仍可用的旧存档。
        let prepared = if service.session.borrow().scope == scope
            && active.as_ref().is_some_and(|item| item.initial.is_some())
        {
            active.take()
        } else {
            None
        };
        let (repo, checkpoint) = match prepared {
            Some(Active {
                repo,
                initial: Some(saved),
                ..
            }) => (repo, Some(saved)),
            _ => Repository::open(&service.root, &scope)?,
        };
        let mut repo = repo;
        let writer_epoch = repo.claim_writer(&writer, false)?;
        #[cfg(windows)]
        {
            let changed = {
                let current = service.session.borrow();
                current.scope != scope || current.cookie != cookie
            };
            if changed && profile::save(&service.root, &scope, &cookie).is_err() {
                eprintln!("[播放] 系统授权存储不可用，仅保留本次会话");
            }
        }
        service.session.send_replace(Session {
            token: token.clone(),
            scope: scope.clone(),
            cookie,
            projection: Mutex::default(),
        });
        *active = Some(Active {
            token: token.clone(),
            repo,
            initial: None,
            writer,
        });
        drop(active);
        service.bind_command_results(&scope);
        Ok(Opened {
            token,
            writer_epoch,
            checkpoint,
        })
    })
    .await
    .map_err(|err| err.to_string())?
}

#[tauri::command]
pub async fn playback_reset(app: AppHandle) -> Result<(), String> {
    let playback = app.state::<Playback>();
    let _opening = playback.opening.lock().await;
    playback.session.send_replace(Session::default());
    playback.clear_command_results_scope();
    let handle = app.clone();
    tokio::task::spawn_blocking(move || {
        let service = handle.state::<Playback>();
        *service.repository.lock().unwrap() = None;
        service.clear_command_results_scope();
        #[cfg(windows)]
        profile::revoke(&service.root)?;
        Repository::clear(&service.root).map_err(|err| err.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn playback_save(
    app: AppHandle,
    token: String,
    writer_epoch: Option<u64>,
    revision: u64,
    queue: Option<Queue>,
    state: State,
) -> Result<bool, String> {
    tokio::task::spawn_blocking(move || {
        let playback = app.state::<Playback>();
        let mut active = playback.repository.lock().unwrap();
        match active.as_mut() {
            Some(active) if active.token == token && playback.session.borrow().token == token => {
                match writer_epoch {
                    Some(epoch) => active
                        .repo
                        .save_owned(&active.writer, epoch, revision, queue, state)
                        .map(|()| true),
                    None => Ok(false),
                }
            }
            _ => Err("STALE_SESSION".into()),
        }
    })
    .await
    .map_err(|err| err.to_string())?
}

#[tauri::command]
pub async fn playback_claim_writer(app: AppHandle, token: String) -> Result<u64, String> {
    tokio::task::spawn_blocking(move || {
        let playback = app.state::<Playback>();
        let mut active = playback.repository.lock().unwrap();
        match active.as_mut() {
            Some(active) if active.token == token && playback.session.borrow().token == token => {
                active
                    .repo
                    .claim_writer(&active.writer, true)?
                    .ok_or("STALE_WRITER".into())
            }
            _ => Err("STALE_SESSION".into()),
        }
    })
    .await
    .map_err(|err| err.to_string())?
}

pub async fn official_url(
    track_id: &str,
    level: &str,
    cookie: &str,
    proxy: Option<&str>,
    real_ip: Option<String>,
    fallback_br: Option<&str>,
) -> Result<Value, String> {
    let client = crate::server::ncm_client();
    let mut query = Query::new()
        .param("id", track_id)
        .param("level", level)
        .cookie(cookie);
    query.proxy = proxy.map(String::from);
    query.real_ip = real_ip;
    let result = client.song_url_v1(&query).await;
    if let Ok(response) = result {
        let body = response.body;
        if body["code"] == 301 {
            return Err("AUTH_REQUIRED".into());
        }
        if body
            .pointer("/data/0/url")
            .and_then(Value::as_str)
            .is_some_and(|s| !s.is_empty())
        {
            return Ok(body);
        }
    }
    let br = fallback_br.ok_or("SOURCE_UNAVAILABLE")?;
    let response = client
        .song_url(&query.param("br", br))
        .await
        .map_err(|_| "NETWORK")?;
    if response.body["code"] == 301 {
        return Err("AUTH_REQUIRED".into());
    }
    Ok(response.body)
}

#[tauri::command]
pub async fn playback_resolve(
    app: AppHandle,
    token: String,
    id: String,
    level: String,
    fallback_br: String,
    real_ip: Option<String>,
    cache_audio: Option<bool>,
) -> Result<Value, String> {
    let mut session = app.state::<Playback>().session.subscribe();
    let cookie = {
        let active = session.borrow();
        if active.token != token || token.is_empty() {
            return Err("STALE_SESSION".into());
        }
        if !has_login_cookie(&active.cookie) {
            return Err("AUTH_REQUIRED".into());
        }
        active.cookie.clone()
    };
    let proxy = settings::current_proxy_uri(&app);
    let request = official_url(
        &id,
        &level,
        &cookie,
        proxy.as_deref(),
        real_ip,
        Some(&fallback_br),
    );
    let mut body = tokio::select! {
        biased;
        _ = session.wait_for(|active| active.token != token) => Err("STALE_SESSION".into()),
        result = tokio::time::timeout(std::time::Duration::from_secs(14), request) => {
            result.map_err(|_| "SOURCE_TIMEOUT")?
        }
    }?;
    if cache_audio == Some(true) {
        if let Some(item) = body.pointer_mut("/data/0") {
            cache::attach(&session, item);
        }
    }
    if session.borrow().token != token {
        return Err("STALE_SESSION".into());
    }
    Ok(body)
}
