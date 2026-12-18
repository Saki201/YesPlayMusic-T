//! 应用设置持久化（对应 Electron 版 electron-store）
//!
//! 前端在每次 settings 变更时通过 'settings' channel 推送完整 settings 对象，
//! 这里落盘到 `%APPDATA%/com.qier222.yesplaymusic-t/settings.json`。
//! 文件结构镜像 electron-store：`{ "settings": {...}, "proxy": "..." }`

use serde_json::Value;
use std::{
    fs,
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex, OnceLock,
    },
    time::Duration,
};
use tauri::Manager;
use tokio::sync::Notify;

pub(crate) fn current_proxy_uri(app: &tauri::AppHandle) -> Option<String> {
    app.state::<Settings>()
        .get_root("proxy")
        .and_then(|v| v.as_str().map(String::from))
        .filter(|s| !s.trim().is_empty())
}

/// 便携版数据目录探测：若可执行文件同级目录存在 `portable.flag` 文件或 `data` 文件夹，
/// 则将所有配置、索引、自定义背景与 WebView2 数据目录统一落盘到 `<exe_dir>/data`，实现真绿色便携。
pub fn portable_data_dir() -> Option<PathBuf> {
    static PORTABLE_DATA_DIR: OnceLock<Option<PathBuf>> = OnceLock::new();
    PORTABLE_DATA_DIR
        .get_or_init(detect_portable_data_dir)
        .clone()
}

fn detect_portable_data_dir() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let exe_dir = exe.parent()?;
    let flag = exe_dir.join("portable.flag");
    let data_dir = exe_dir.join("data");
    if flag.is_file() || data_dir.is_dir() {
        let _ = fs::create_dir_all(&data_dir);
        return Some(data_dir);
    }
    None
}

/// 统一应用数据目录：便携模式优先返回 `<exe_dir>/data`，安装模式返回 `%APPDATA%/com.qier222.yesplaymusic-t`。
pub fn app_data_dir(app: &tauri::AppHandle) -> PathBuf {
    static APP_DATA_DIR: OnceLock<PathBuf> = OnceLock::new();
    APP_DATA_DIR
        .get_or_init(|| {
            if let Some(dir) = portable_data_dir() {
                return dir;
            }
            let dir = app
                .path()
                .app_config_dir()
                .unwrap_or_else(|_| PathBuf::from("."));
            let _ = fs::create_dir_all(&dir);
            dir
        })
        .clone()
}

pub struct Settings {
    data: Arc<Mutex<Value>>,
    path: Arc<PathBuf>,
    dirty: Arc<AtomicBool>,
    notify: Arc<Notify>,
}

/// 在不截断旧目标文件的前提下原子替换文件（Windows 借助短重试；失败则保留旧文件完整并清理临时文件）
pub fn atomic_write_bytes(path: &std::path::Path, bytes: &[u8]) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("创建目录失败: {e}"))?;
    }
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let tmp_name = format!(
        ".{}.{}.{}.tmp",
        path.file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("data"),
        std::process::id(),
        stamp
    );
    let tmp_path = path.with_file_name(tmp_name);
    let write_res: Result<(), String> = (|| {
        use std::io::Write;
        let mut f = fs::File::create(&tmp_path)
            .map_err(|e| format!("创建临时文件失败: {e}"))?;
        f.write_all(bytes)
            .map_err(|e| format!("写入临时文件失败: {e}"))?;
        f.sync_all()
            .map_err(|e| format!("刷盘临时文件失败: {e}"))?;
        Ok(())
    })();
    if let Err(err) = write_res {
        let _ = fs::remove_file(&tmp_path);
        return Err(err);
    }

    let mut last_err = None;
    for attempt in 0..4 {
        match fs::rename(&tmp_path, path) {
            Ok(()) => return Ok(()),
            Err(e) => {
                last_err = Some(e);
                if attempt < 3 {
                    std::thread::sleep(std::time::Duration::from_millis(15 * (attempt + 1)));
                }
            }
        }
    }
    let _ = fs::remove_file(&tmp_path);
    Err(format!(
        "原子替换文件失败（已保留原有配置完整）: {}",
        last_err
            .map(|e| e.to_string())
            .unwrap_or_else(|| "unknown".into())
    ))
}

impl Settings {
    pub fn load(app: &tauri::AppHandle) -> Self {
        let dir = app_data_dir(app);
        let path = Arc::new(dir.join("settings.json"));

        let data = fs::read_to_string(path.as_ref())
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_else(|| serde_json::json!({}));

        let data = Arc::new(Mutex::new(data));
        let dirty = Arc::new(AtomicBool::new(false));
        let notify = Arc::new(Notify::new());

        // 后台单写协程：将高频设置变更（如滑块拖拽、托盘切换、快捷键）合并防抖后在阻塞池原子落盘，
        // 彻底避免在 Tokio worker 线程或 Win32 UI 主线程中阻塞 fsync / thread::sleep。
        {
            let data = Arc::clone(&data);
            let path = Arc::clone(&path);
            let dirty = Arc::clone(&dirty);
            let notify = Arc::clone(&notify);
            tauri::async_runtime::spawn(async move {
                loop {
                    notify.notified().await;
                    tokio::time::sleep(Duration::from_millis(350)).await;
                    if !dirty.swap(false, Ordering::AcqRel) {
                        continue;
                    }
                    let serialized = {
                        let guard = data.lock().unwrap_or_else(|e| e.into_inner());
                        serde_json::to_string_pretty(&*guard).ok()
                    };
                    if let Some(text) = serialized {
                        let path_clone = Arc::clone(&path);
                        let _ = tokio::task::spawn_blocking(move || {
                            let _ = atomic_write_bytes(path_clone.as_ref(), text.as_bytes());
                        })
                        .await;
                    }
                }
            });
        }

        Self {
            data,
            path,
            dirty,
            notify,
        }
    }

    fn lock_data(&self) -> std::sync::MutexGuard<'_, Value> {
        self.data.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn schedule_save(&self) {
        self.dirty.store(true, Ordering::Release);
        self.notify.notify_one();
    }

    fn save(&self, data: &Value) -> Result<(), String> {
        let text = serde_json::to_string_pretty(data)
            .map_err(|e| format!("序列化设置失败: {e}"))?;
        let res = atomic_write_bytes(self.path.as_ref(), text.as_bytes());
        if res.is_ok() {
            self.dirty.store(false, Ordering::Release);
        }
        res
    }

    /// 进程退出前强制落盘所有待刷新的异步防抖写入
    pub fn flush_sync(&self) {
        if !self.dirty.swap(false, Ordering::AcqRel) {
            return;
        }
        let text = {
            let guard = self.lock_data();
            serde_json::to_string_pretty(&*guard).ok()
        };
        if let Some(text) = text {
            let _ = atomic_write_bytes(self.path.as_ref(), text.as_bytes());
        }
    }

    /// 串行事务更新顶层键：在同一把锁内读改写并原子落盘，失败自动回滚内存快照
    pub fn update_root_with<F>(&self, key: &str, f: F) -> Result<Value, String>
    where
        F: FnOnce(Option<&Value>) -> Result<Value, String>,
    {
        let mut data = self.lock_data();
        let prev = data.get(key).cloned();
        let next = f(prev.as_ref())?;
        data[key] = next.clone();
        if let Err(e) = self.save(&data) {
            if let Some(old) = prev {
                data[key] = old;
            } else if let Some(obj) = data.as_object_mut() {
                obj.remove(key);
            }
            return Err(e);
        }
        Ok(next)
    }

    /// 更新 settings 子对象（前端推送的 state.settings），内存即时生效 + 异步合并防抖落盘
    pub fn update_settings(&self, settings: Value) -> Value {
        let mut data = self.lock_data();
        if data.get("settings") == Some(&settings) {
            return settings;
        }
        let previous = std::mem::replace(&mut data["settings"], settings);
        drop(data);
        self.schedule_save();
        previous
    }

    /// 读取 settings.<key> 字符串值
    pub fn get_setting_str(&self, key: &str) -> Option<String> {
        self.lock_data()
            .get("settings")
            .and_then(|s| s.get(key))
            .and_then(|v| v.as_str())
            .map(String::from)
    }

    /// 读取 settings.<key> 原始值
    #[allow(dead_code)]
    pub fn get_setting(&self, key: &str) -> Option<Value> {
        self.lock_data()
            .get("settings")
            .and_then(|s| s.get(key))
            .cloned()
    }

    /// 读取/写入顶层键（如 proxy、lxSources、downloadConfig）
    #[allow(dead_code)]
    pub fn get_root(&self, key: &str) -> Option<Value> {
        self.lock_data().get(key).cloned()
    }

    pub fn set_root(&self, key: &str, value: Value) {
        let mut data = self.lock_data();
        if data.get(key) == Some(&value) {
            return;
        }
        data[key] = value;
        drop(data);
        self.schedule_save();
    }

    /// 带错误传播的顶层键原子落盘，失败时回滚内存快照
    pub fn try_set_root(&self, key: &str, value: Value) -> Result<(), String> {
        let mut data = self.lock_data();
        let prev = data.get(key).cloned();
        data[key] = value;
        if let Err(e) = self.save(&data) {
            if let Some(old) = prev {
                data[key] = old;
            } else if let Some(obj) = data.as_object_mut() {
                obj.remove(key);
            }
            return Err(e);
        }
        Ok(())
    }

    /// 原子修改顶层对象键中的单个字段（读改写在同一把锁内完成，异步防抖落盘）
    pub fn set_root_key(&self, root: &str, key: &str, value: Value) {
        let mut data = self.lock_data();
        if !data.get(root).map(|v| v.is_object()).unwrap_or(false) {
            data[root] = serde_json::json!({});
        }
        data[root][key] = value;
        drop(data);
        self.schedule_save();
    }

    /// 写入 settings.<key>（内存即时更新 + 异步防抖落盘）
    pub fn set_setting(&self, key: &str, value: Value) {
        let mut data = self.lock_data();
        if !data.get("settings").map(|s| s.is_object()).unwrap_or(false) {
            data["settings"] = serde_json::json!({});
        }
        data["settings"][key] = value;
        drop(data);
        self.schedule_save();
    }

    /// 修改 settings.shortcuts 中指定 id 的某个字段
    /// （对照 ipcMain.js 'updateShortcut'：kind 为 'shortcut' 或 'globalShortcut'）
    pub fn update_shortcut(&self, id: &str, kind: &str, accel: &str) {
        let mut data = self.lock_data();
        let shortcuts = data
            .get_mut("settings")
            .and_then(|s| s.get_mut("shortcuts"))
            .and_then(|v| v.as_array_mut());
        if let Some(items) = shortcuts {
            for item in items.iter_mut() {
                if item.get("id").and_then(|v| v.as_str()) == Some(id) {
                    item[kind] = Value::String(accel.to_string());
                    break;
                }
            }
            drop(data);
            self.schedule_save();
        }
    }
}
