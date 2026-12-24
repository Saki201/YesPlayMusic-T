//! 插件注册表数据结构、持久化、冷启动安全模式恢复与无锁快照水合。

use crate::extensions::archive::validate_entry_path;
use crate::extensions::assets::ThemeAssets;
use crate::extensions::config::{self, ConfigRecord};
use crate::extensions::manifest::{self, Contribution, PluginEntry, PluginManifest};
use crate::extensions::permissions::{effective_grant, has_missing_required, PermissionGrant};
use crate::settings::atomic_write_bytes;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

pub(crate) const REGISTRY_VERSION: u32 = 1;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InstalledRecord {
    pub id: String,
    pub version: String,
    pub sha256: String,
    pub manifest: PluginManifest,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub asset_hashes: BTreeMap<String, String>,
    pub enabled: bool,
    pub generation: u64,
    pub installed_at: u64,
    pub updated_at: u64,
    pub source: String,
    #[serde(default)]
    pub pending_permission_review: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlatformSelections {
    #[serde(default)]
    pub desktop: BTreeMap<String, String>,
    #[serde(default)]
    pub mobile: BTreeMap<String, String>,
}

fn default_scripts_enabled() -> bool {
    true
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Registry {
    pub version: u32,
    #[serde(default)]
    pub safe_mode: bool,
    #[serde(default = "default_scripts_enabled")]
    pub scripts_enabled: bool,
    #[serde(default)]
    pub boot_pending: bool,
    #[serde(default)]
    pub quarantined: BTreeSet<String>,
    #[serde(default)]
    pub packages: BTreeMap<String, InstalledRecord>,
    #[serde(default)]
    pub selections: PlatformSelections,
    /// `profile -> pluginId -> PermissionGrant`
    #[serde(default)]
    pub permissions: BTreeMap<String, BTreeMap<String, PermissionGrant>>,
}

impl Registry {
    /// 只重选当前平台的外观，脚本策略由用户独立管理。
    pub fn select_theme(&mut self, platform: &str, id: &str) -> Result<(), String> {
        if self.safe_mode || self.quarantined.contains(id) {
            return Err("PLUGIN_DENIED: 安全模式或隔离状态下无法应用主题".into());
        }
        let (target, selections) = match platform {
            "desktop" => ("windows", &mut self.selections.desktop),
            "mobile" => ("android", &mut self.selections.mobile),
            _ => return Err("INVALID_ARGUMENT: 无效平台".into()),
        };
        let slots: Vec<&str> = if let Some(slots) = manifest::builtin_slots(id) {
            slots.iter().filter_map(Value::as_str).collect()
        } else {
            let record = self
                .packages
                .get(id)
                .ok_or("INVALID_ARGUMENT: 插件不存在")?;
            if !record.manifest.targets.iter().any(|name| name == target) {
                return Err("UNSUPPORTED_CAPABILITY: 主题与当前平台不匹配".into());
            }
            record
                .manifest
                .contributes
                .iter()
                .filter(|c| c.platform.as_deref().is_none_or(|p| p == platform))
                .filter(|c| match c.slot.as_str() {
                    "theme.tokens" => c.scope.as_deref().unwrap_or("global") == "global",
                    slot => {
                        (slot.starts_with("player.") || slot.starts_with("client."))
                            && manifest::supports_slot_surface(slot, platform)
                    }
                })
                .map(|c| c.slot.as_str())
                .collect()
        };
        if !slots.contains(&"theme.tokens") {
            return Err("INVALID_ARGUMENT: 缺少当前平台的全局主题".into());
        }
        selections.retain(|slot, _| !slot.starts_with("player.") && !slot.starts_with("client."));
        for slot in slots {
            selections.insert(slot.to_owned(), id.to_owned());
        }
        Ok(())
    }
}

impl Default for Registry {
    fn default() -> Self {
        Self {
            version: REGISTRY_VERSION,
            safe_mode: false,
            scripts_enabled: true,
            boot_pending: false,
            quarantined: BTreeSet::new(),
            packages: BTreeMap::new(),
            selections: PlatformSelections::default(),
            permissions: BTreeMap::new(),
        }
    }
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PackagePreview {
    pub path: String,
    pub sha256: String,
    pub manifest: PluginManifest,
    pub is_update: bool,
    pub previous_version: Option<String>,
    pub added_permissions: Vec<String>,
    pub previously_revoked: Vec<String>,
    pub requires_reconfirm: bool,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HydratedPackage {
    pub manifest_version: u32,
    pub id: String,
    pub name: String,
    pub version: String,
    pub publisher: String,
    pub description: String,
    pub license: String,
    pub sha256: String,
    pub targets: Vec<String>,
    pub entry: Option<PluginEntry>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub assets: Option<ThemeAssets>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub theme_engine: Option<Value>,
    pub contributes: Vec<Contribution>,
    pub permissions: Vec<String>,
    pub optional_permissions: Vec<String>,
    pub granted_permissions: Vec<String>,
    pub revoked_permissions: Vec<String>,
    pub enabled: bool,
    pub runnable: bool,
    pub unsupported_capabilities: Vec<String>,
    pub unsupported_optional_permissions: Vec<String>,
    pub generation: u64,
    pub pending_permission_review: bool,
    pub quarantined: bool,
    pub source: String,
    pub views: BTreeMap<String, Value>,
    pub themes: BTreeMap<String, BTreeMap<String, String>>,
    pub config: ConfigRecord,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExtensionStateSnapshot {
    pub safe_mode: bool,
    pub scripts_enabled: bool,
    pub quarantined: Vec<String>,
    pub selections: PlatformSelections,
    pub packages: Vec<HydratedPackage>,
}

pub(crate) fn registry_path(root: &Path) -> PathBuf {
    root.join("registry.json")
}

pub(crate) fn package_dir(root: &Path, id: &str, version: &str) -> PathBuf {
    root.join("packages").join(id).join(version)
}

pub(crate) fn load_registry(root: &Path) -> Option<Registry> {
    let bytes = fs::read(registry_path(root)).ok()?;
    let reg: Registry = serde_json::from_slice(&bytes).ok()?;
    (reg.version == REGISTRY_VERSION).then_some(reg)
}

pub(crate) fn save_registry(root: &Path, reg: &Registry) -> Result<(), String> {
    let bytes = serde_json::to_vec_pretty(reg).map_err(|e| e.to_string())?;
    atomic_write_bytes(&registry_path(root), &bytes)
}

/// 启动时应用兼容性降级与未健康退出保护，返回是否需要落盘注册表。
pub(crate) fn apply_boot_recovery(reg: &mut Registry) -> bool {
    let mut capability_disabled = false;
    // 保留旧清单用于卸载和更新，但不继续运行声明了宿主不支持能力的版本。
    for record in reg.packages.values_mut() {
        if !manifest::unsupported_required_capabilities(&record.manifest).is_empty() {
            if record.enabled {
                capability_disabled = true;
            }
            record.enabled = false;
            record.generation = record.generation.saturating_add(1);
        }
    }
    // 上次启动尚未标记健康且存在已启用外部插件 -> 自动触发安全模式并隔离
    let was_pending = reg.boot_pending;
    if reg.boot_pending {
        let active_ids: Vec<String> = reg
            .packages
            .iter()
            .filter(|(_, p)| p.enabled)
            .map(|(id, _)| id.clone())
            .collect();
        if !active_ids.is_empty() {
            reg.safe_mode = true;
            for id in active_ids {
                reg.quarantined.insert(id);
            }
        }
    }
    reg.boot_pending = reg.packages.values().any(|p| p.enabled) && !reg.safe_mode;
    // 空注册表无需在主窗口创建前同步写盘。事务恢复、能力降级和上次启动标记仍需落盘。
    was_pending || capability_disabled || !reg.packages.is_empty()
}

pub(crate) fn hydrate_package(
    root: &Path,
    reg: &Registry,
    rec: &InstalledRecord,
    profile: &str,
) -> HydratedPackage {
    let dir = package_dir(root, &rec.id, &rec.version);
    let mut views = BTreeMap::new();
    let mut themes = BTreeMap::new();
    for contrib in &rec.manifest.contributes {
        if let Some(view_path) = &contrib.view {
            if let Ok(norm) = validate_entry_path(view_path) {
                if let Ok(bytes) = fs::read(dir.join(&norm)) {
                    if let Ok(val) = serde_json::from_slice::<Value>(&bytes) {
                        if manifest::validate_view(&rec.manifest, &contrib.slot, &val).is_ok() {
                            views.insert(view_path.clone(), val);
                        }
                    }
                }
            }
        }
        if let Some(token_path) = &contrib.tokens {
            if let Ok(norm) = validate_entry_path(token_path) {
                if let Ok(bytes) = fs::read(dir.join(&norm)) {
                    if let Ok(val) = serde_json::from_slice::<Value>(&bytes) {
                        if let Ok(tokens) = manifest::validate_theme_tokens(&val) {
                            themes.insert(token_path.clone(), tokens);
                        }
                    }
                }
            }
        }
    }
    let grant = effective_grant(
        &rec.manifest,
        reg.permissions.get(profile).and_then(|m| m.get(&rec.id)),
    );
    let missing_required = has_missing_required(&rec.manifest, &grant);
    let unsupported_capabilities = manifest::unsupported_required_capabilities(&rec.manifest);
    let unsupported_optional_permissions =
        manifest::unsupported_optional_permissions(&rec.manifest);
    let granted = grant.granted.into_iter().collect();
    let revoked = grant.revoked.into_iter().collect();
    let config = config::read_config(
        root,
        profile,
        &rec.id,
        &rec.manifest.config.defaults,
        rec.manifest.config.schema_version,
    );
    HydratedPackage {
        manifest_version: rec.manifest.manifest_version,
        id: rec.id.clone(),
        name: rec.manifest.name.clone(),
        version: rec.version.clone(),
        publisher: rec.manifest.publisher.clone(),
        description: rec.manifest.description.clone(),
        license: rec.manifest.license.clone(),
        sha256: rec.sha256.clone(),
        targets: rec.manifest.targets.clone(),
        entry: rec.manifest.entry.clone(),
        assets: rec.manifest.assets.clone(),
        theme_engine: rec.manifest.theme_engine.clone(),
        contributes: rec.manifest.contributes.clone(),
        permissions: rec.manifest.permissions.clone(),
        optional_permissions: rec.manifest.optional_permissions.clone(),
        granted_permissions: granted,
        revoked_permissions: revoked,
        enabled: rec.enabled
            && !reg.quarantined.contains(&rec.id)
            && !missing_required
            && unsupported_capabilities.is_empty(),
        runnable: unsupported_capabilities.is_empty(),
        unsupported_capabilities,
        unsupported_optional_permissions,
        generation: rec.generation,
        pending_permission_review: rec.pending_permission_review || missing_required,
        quarantined: reg.quarantined.contains(&rec.id),
        source: rec.source.clone(),
        views,
        themes,
        config,
    }
}

pub(crate) fn hydrate_snapshot(
    root: &Path,
    reg: &Registry,
    profile: &str,
) -> ExtensionStateSnapshot {
    let packages = reg
        .packages
        .values()
        .map(|rec| hydrate_package(root, reg, rec, profile))
        .collect();
    ExtensionStateSnapshot {
        safe_mode: reg.safe_mode,
        scripts_enabled: reg.scripts_enabled,
        quarantined: reg.quarantined.iter().cloned().collect(),
        selections: reg.selections.clone(),
        packages,
    }
}
