//! 插件配置仓储：按 `(profile, pluginId)` 隔离存储，执行 64 KiB 配额与原子落盘。

use crate::settings::atomic_write_bytes;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::fs;
use std::path::{Path, PathBuf};

pub(crate) const MAX_CONFIG_BYTES: usize = 64 * 1024;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ConfigRecord {
    pub schema_version: u32,
    pub values: Map<String, Value>,
}

pub(crate) fn config_dir(root: &Path, profile: &str, id: &str) -> PathBuf {
    root.join("data").join(profile).join(id)
}

pub(crate) fn config_path(root: &Path, profile: &str, id: &str) -> PathBuf {
    config_dir(root, profile, id).join("config.json")
}

pub(crate) fn read_config(
    root: &Path,
    profile: &str,
    id: &str,
    defaults: &Map<String, Value>,
    schema_version: u32,
) -> ConfigRecord {
    if let Ok(bytes) = fs::read(config_path(root, profile, id)) {
        if let Ok(rec) = serde_json::from_slice::<ConfigRecord>(&bytes) {
            return rec;
        }
    }
    ConfigRecord {
        schema_version: schema_version.max(1),
        values: defaults.clone(),
    }
}

pub(crate) fn read_raw_config_bytes(
    root: &Path,
    profile: &str,
    id: &str,
) -> Result<Option<Vec<u8>>, String> {
    match fs::read(config_path(root, profile, id)) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("备份插件配置失败: {e}")),
    }
}

pub(crate) fn write_config(
    root: &Path,
    profile: &str,
    id: &str,
    cfg: &ConfigRecord,
) -> Result<(), String> {
    let bytes = serde_json::to_vec(cfg).map_err(|e| e.to_string())?;
    if bytes.len() > MAX_CONFIG_BYTES {
        return Err("STORAGE_FULL: 插件配置超过 64 KiB 配额".into());
    }
    atomic_write_bytes(&config_path(root, profile, id), &bytes)
}

pub(crate) fn restore_raw_config_bytes(
    root: &Path,
    profile: &str,
    id: &str,
    raw: Option<&[u8]>,
) -> Result<(), String> {
    let path = config_path(root, profile, id);
    match raw {
        Some(bytes) => atomic_write_bytes(&path, bytes),
        None => {
            if let Err(e) = fs::remove_file(&path) {
                if e.kind() != std::io::ErrorKind::NotFound {
                    return Err(format!("回滚插件配置失败: {e}"));
                }
            }
            let _ = fs::remove_dir(config_dir(root, profile, id));
            Ok(())
        }
    }
}

pub(crate) fn remove_config_dir(root: &Path, profile: &str, id: &str) {
    let _ = fs::remove_dir_all(config_dir(root, profile, id));
}
