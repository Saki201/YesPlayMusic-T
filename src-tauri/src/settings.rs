//! 应用设置持久化（对应 Electron 版 electron-store）
//!
//! 前端在每次 settings 变更时通过 'settings' channel 推送完整 settings 对象，
//! 这里落盘到 `%APPDATA%/com.qier222.yesplaymusic-t/settings.json`。
//! 文件结构镜像 electron-store：`{ "settings": {...}, "proxy": "..." }`

use serde_json::Value;
use std::{fs, path::PathBuf, sync::Mutex};
use tauri::Manager;

/// 便携版数据目录探测：若可执行文件同级目录存在 `portable.flag` 文件或 `data` 文件夹，
/// 则将所有配置、索引、自定义背景与 WebView2 数据目录统一落盘到 `<exe_dir>/data`，实现真绿色便携。
pub fn portable_data_dir() -> Option<PathBuf> {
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
    if let Some(dir) = portable_data_dir() {
        return dir;
    }
    let dir = app
        .path()
        .app_config_dir()
        .unwrap_or_else(|_| PathBuf::from("."));
    let _ = fs::create_dir_all(&dir);
    dir
}

pub struct Settings {
    data: Mutex<Value>,
    path: PathBuf,
}

impl Settings {
    pub fn load(app: &tauri::AppHandle) -> Self {
        let dir = app_data_dir(app);
        let path = dir.join("settings.json");

        let data = fs::read_to_string(&path)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_else(|| serde_json::json!({}));

        Self {
            data: Mutex::new(data),
            path,
        }
    }

    fn save(&self, data: &Value) {
        if let Ok(text) = serde_json::to_string_pretty(data) {
            let _ = fs::write(&self.path, text);
        }
    }

    /// 更新 settings 子对象（前端推送的 state.settings）
    pub fn update_settings(&self, settings: Value) {
        let mut data = self.data.lock().unwrap();
        data["settings"] = settings;
        self.save(&data);
    }

    /// 读取 settings.<key> 字符串值
    pub fn get_setting_str(&self, key: &str) -> Option<String> {
        self.data
            .lock()
            .unwrap()
            .get("settings")
            .and_then(|s| s.get(key))
            .and_then(|v| v.as_str())
            .map(String::from)
    }

    /// 读取 settings.<key> 原始值
    #[allow(dead_code)]
    pub fn get_setting(&self, key: &str) -> Option<Value> {
        self.data
            .lock()
            .unwrap()
            .get("settings")
            .and_then(|s| s.get(key))
            .cloned()
    }

    /// 读取/写入顶层键（如 proxy）
    #[allow(dead_code)]
    pub fn get_root(&self, key: &str) -> Option<Value> {
        self.data.lock().unwrap().get(key).cloned()
    }

    pub fn set_root(&self, key: &str, value: Value) {
        let mut data = self.data.lock().unwrap();
        data[key] = value;
        self.save(&data);
    }

    /// 原子修改顶层对象键中的单个字段（读改写在同一把锁内完成，避免并发丢键）
    pub fn set_root_key(&self, root: &str, key: &str, value: Value) {
        let mut data = self.data.lock().unwrap();
        if !data.get(root).map(|v| v.is_object()).unwrap_or(false) {
            data[root] = serde_json::json!({});
        }
        data[root][key] = value;
        self.save(&data);
    }

    /// 写入 settings.<key>
    pub fn set_setting(&self, key: &str, value: Value) {
        let mut data = self.data.lock().unwrap();
        if !data.get("settings").map(|s| s.is_object()).unwrap_or(false) {
            data["settings"] = serde_json::json!({});
        }
        data["settings"][key] = value;
        self.save(&data);
    }

    /// 修改 settings.shortcuts 中指定 id 的某个字段
    /// （对照 ipcMain.js 'updateShortcut'：kind 为 'shortcut' 或 'globalShortcut'）
    pub fn update_shortcut(&self, id: &str, kind: &str, accel: &str) {
        let mut data = self.data.lock().unwrap();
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
            self.save(&data);
        }
    }
}
