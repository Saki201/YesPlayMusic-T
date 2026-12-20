//! Tauri 插件宿主命令入口：将前端 IPC 路由至存储领域与运行时生命周期协调器。

use crate::extensions::archive::{read_archive_file_bounded, unpack_zip};
use crate::extensions::config::ConfigRecord;
use crate::extensions::coordinator::{RuntimeCoordinator, RuntimeUpdate};
use crate::extensions::manifest::validate_archive;
use crate::extensions::registry::{ExtensionStateSnapshot, PackagePreview};
use crate::extensions::runtime::{self, PluginRuntimeManager, RuntimeDispatchResult, RuntimeStats};
use crate::extensions::ExtensionStore;
use crate::settings;
use serde_json::{Map, Value};
use std::collections::BTreeMap;
use std::path::Path;
use tauri::{AppHandle, Manager};
use tauri_plugin_dialog::DialogExt;

pub fn init(app: &AppHandle) {
    let dir = settings::app_data_dir(app).join("extensions");
    app.manage(PluginRuntimeManager::new(runtime::valid_storage_root(&dir)));
    app.manage(RuntimeCoordinator::new());
    app.manage(ExtensionStore::open(dir));
}

#[tauri::command]
pub async fn ext_get_state(
    app: AppHandle,
    profile: String,
) -> Result<ExtensionStateSnapshot, String> {
    tokio::task::spawn_blocking(move || app.state::<ExtensionStore>().get_state(&profile))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn ext_read_theme_assets(
    app: AppHandle,
    window: tauri::WebviewWindow,
    plugin_id: String,
    profile: String,
) -> Result<BTreeMap<String, String>, String> {
    if window.label() != "main" {
        return Err("FORBIDDEN".into());
    }
    tokio::task::spawn_blocking(move || {
        app.state::<ExtensionStore>()
            .read_theme_assets(&plugin_id, &profile)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn ext_pick_and_preview(
    app: AppHandle,
    profile: String,
) -> Result<Option<PackagePreview>, String> {
    let picked = app
        .dialog()
        .file()
        .add_filter("YesPlayMusic-T 插件包", &["ypmplugin", "zip"])
        .blocking_pick_file();
    let Some(file_path) = picked else {
        return Ok(None);
    };
    let path = file_path
        .into_path()
        .map_err(|_| "INVALID_ARGUMENT: 无法读取本地插件文件路径")?;
    let path_str = path.to_string_lossy().into_owned();
    tokio::task::spawn_blocking(move || {
        let bytes = read_archive_file_bounded(&path)?;
        app.state::<ExtensionStore>()
            .preview_bytes(&path_str, &bytes, &profile)
            .map(Some)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn ext_install_package(
    app: AppHandle,
    path: String,
    profile: String,
    granted_permissions: Vec<String>,
    plugin_id: Option<String>,
    expected_sha256: Option<String>,
) -> Result<ExtensionStateSnapshot, String> {
    let package = tokio::task::spawn_blocking(move || {
        let bytes = read_archive_file_bounded(Path::new(&path))?;
        validate_archive(unpack_zip(&bytes)?)
    })
    .await
    .map_err(|e| e.to_string())??;
    if plugin_id
        .as_deref()
        .is_some_and(|expected| expected != package.manifest.id)
    {
        return Err("STALE_PREVIEW: 插件包标识与预览不一致".into());
    }

    if expected_sha256
        .as_deref()
        .is_some_and(|hash| hash != package.sha256)
    {
        return Err("STALE_PREVIEW: 文件内容已变化，请重新导入".into());
    }
    let package_id = package.manifest.id.clone();
    tokio::task::spawn_blocking(move || {
        let store = app.state::<ExtensionStore>();
        let runtime = app.state::<PluginRuntimeManager>();
        let coordinator = app.state::<RuntimeCoordinator>();
        coordinator.change_runtime(&runtime, RuntimeUpdate::Plugin(&package_id), || {
            store.install_validated(package, &profile, &granted_permissions, "local-file")
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn ext_set_enabled(
    app: AppHandle,
    plugin_id: String,
    enabled: bool,
    profile: String,
    granted_permissions: Option<Vec<String>>,
    theme_platform: Option<String>,
) -> Result<ExtensionStateSnapshot, String> {
    tokio::task::spawn_blocking(move || {
        let store = app.state::<ExtensionStore>();
        let runtime = app.state::<PluginRuntimeManager>();
        let coordinator = app.state::<RuntimeCoordinator>();
        coordinator.change_runtime(&runtime, RuntimeUpdate::Plugin(&plugin_id), || {
            if let Some(platform) = theme_platform {
                if !enabled || granted_permissions.is_some() {
                    return Err("INVALID_ARGUMENT: 应用主题须使用已确认的权限".into());
                }
                return store.apply_theme(&platform, &plugin_id, &profile);
            }
            store.set_enabled(
                &plugin_id,
                enabled,
                &profile,
                granted_permissions.as_deref(),
            )
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn ext_update_permissions(
    app: AppHandle,
    plugin_id: String,
    profile: String,
    granted: Vec<String>,
    revoked: Vec<String>,
) -> Result<ExtensionStateSnapshot, String> {
    tokio::task::spawn_blocking(move || {
        let store = app.state::<ExtensionStore>();
        let runtime = app.state::<PluginRuntimeManager>();
        let coordinator = app.state::<RuntimeCoordinator>();
        coordinator.change_runtime(&runtime, RuntimeUpdate::Plugin(&plugin_id), || {
            store.update_permissions(&plugin_id, &profile, &granted, &revoked)
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn ext_select_slot(
    app: AppHandle,
    platform: String,
    slot: String,
    plugin_id: Option<String>,
    profile: String,
) -> Result<ExtensionStateSnapshot, String> {
    tokio::task::spawn_blocking(move || {
        app.state::<ExtensionStore>()
            .select_slot(&platform, &slot, plugin_id.as_deref(), &profile)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn ext_set_safe_mode(
    app: AppHandle,
    enabled: bool,
    profile: String,
) -> Result<ExtensionStateSnapshot, String> {
    tokio::task::spawn_blocking(move || {
        let store = app.state::<ExtensionStore>();
        let runtime = app.state::<PluginRuntimeManager>();
        let coordinator = app.state::<RuntimeCoordinator>();
        coordinator.change_runtime(&runtime, RuntimeUpdate::All, || {
            store.set_safe_mode(enabled, &profile)
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn ext_set_scripts_enabled(
    app: AppHandle,
    enabled: bool,
    profile: String,
) -> Result<ExtensionStateSnapshot, String> {
    tokio::task::spawn_blocking(move || {
        let store = app.state::<ExtensionStore>();
        let runtime = app.state::<PluginRuntimeManager>();
        let coordinator = app.state::<RuntimeCoordinator>();
        coordinator.change_runtime(&runtime, RuntimeUpdate::All, || {
            store.set_scripts_enabled(enabled, &profile)
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn ext_runtime_dispatch(
    app: AppHandle,
    profile: String,
    plugin_id: String,
    generation: u64,
    event_type: String,
    payload: Value,
    timeout_ms: Option<u64>,
) -> Result<RuntimeDispatchResult, String> {
    let runtime = app.state::<PluginRuntimeManager>();
    let lifecycle_epoch = runtime.capture_dispatch_epoch(&plugin_id)?;
    let (script, granted) = app
        .state::<ExtensionStore>()
        .resolve_worker_launch(&profile, &plugin_id, generation)?;

    let res = runtime
        .dispatch_at_epoch(
            &profile,
            &plugin_id,
            generation,
            lifecycle_epoch,
            script,
            &granted,
            &event_type,
            payload,
            timeout_ms,
        )
        .await;

    if res.quarantined {
        tokio::task::spawn_blocking(move || {
            let store = app.state::<ExtensionStore>();
            let runtime = app.state::<PluginRuntimeManager>();
            let coordinator = app.state::<RuntimeCoordinator>();
            let update = RuntimeUpdate::Quarantine(&plugin_id, lifecycle_epoch);
            coordinator.change_runtime(&runtime, update, || {
                store.quarantine_plugin(&plugin_id, generation)
            })
        })
        .await
        .map_err(|e| e.to_string())??;
    }
    Ok(res)
}

#[tauri::command]
pub async fn ext_runtime_stop(app: AppHandle, plugin_id: Option<String>) -> Result<(), String> {
    tokio::task::spawn_blocking(move || {
        let runtime = app.state::<PluginRuntimeManager>();
        let coordinator = app.state::<RuntimeCoordinator>();
        let update = match plugin_id.as_deref() {
            Some(id) if !id.is_empty() => RuntimeUpdate::Plugin(id),
            _ => RuntimeUpdate::All,
        };
        coordinator.change_runtime(&runtime, update, || Ok(()))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn ext_runtime_stats(app: AppHandle) -> RuntimeStats {
    app.state::<PluginRuntimeManager>().stats().await
}

#[tauri::command]
pub async fn ext_mark_healthy(app: AppHandle) -> Result<(), String> {
    tokio::task::spawn_blocking(move || app.state::<ExtensionStore>().mark_healthy())
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn ext_restore_defaults(
    app: AppHandle,
    platform: Option<String>,
    profile: String,
) -> Result<ExtensionStateSnapshot, String> {
    tokio::task::spawn_blocking(move || {
        app.state::<ExtensionStore>()
            .restore_defaults(platform.as_deref(), &profile)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn ext_uninstall_package(
    app: AppHandle,
    plugin_id: String,
    profile: String,
    remove_config: bool,
) -> Result<ExtensionStateSnapshot, String> {
    tokio::task::spawn_blocking(move || {
        let store = app.state::<ExtensionStore>();
        let runtime = app.state::<PluginRuntimeManager>();
        let coordinator = app.state::<RuntimeCoordinator>();
        coordinator.change_runtime(&runtime, RuntimeUpdate::Plugin(&plugin_id), || {
            let snapshot = store.uninstall(&plugin_id, &profile, remove_config)?;
            if remove_config {
                runtime.remove_plugin_storage(&plugin_id);
            }
            Ok(snapshot)
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn ext_set_config(
    app: AppHandle,
    plugin_id: String,
    profile: String,
    values: Map<String, Value>,
) -> Result<ConfigRecord, String> {
    tokio::task::spawn_blocking(move || {
        app.state::<ExtensionStore>()
            .set_config(&plugin_id, &profile, values)
    })
    .await
    .map_err(|e| e.to_string())?
}
