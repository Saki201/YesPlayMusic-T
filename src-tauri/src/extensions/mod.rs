//! E1 通用声明式插件宿主仓储：安装、权限绑定、事务更新回滚、配置迁移与安全模式。
//!
//! Phase 4 模块拆分与并发设计：
//! - `registry`：注册表状态、持久化、冷启动恢复与无锁快照水合；
//! - `permissions`：按 `(pluginId, publisher, profile)` 的权限判定与增量授权/撤权；
//! - `config`：按 `(profile, pluginId)` 的配置配额与原子落盘；
//! - `migration`：暂存目录安装、同版本备份切换、配置副本迁移、即时回滚与崩溃恢复；
//! - `coordinator`：解耦运行时停机屏障与注册表写入；
//! - `ExtensionStore`：`RwLock<Arc<Registry>>` 快照读 + `Mutex<()>` 串行化写入，
//!   所有文件 I/O 与水合均在状态读锁之外完成，权限写入期间仍可读取已提交的状态。

pub mod archive;
mod assets;
mod commands;
mod config;
mod coordinator;
pub mod manifest;
mod migration;
mod permissions;
mod registry;
pub mod runtime;
mod surface;
mod interface;
mod theme_engine;

#[cfg(test)]
mod tests;

pub use commands::*;
pub use config::ConfigRecord;
pub use permissions::PermissionGrant;
pub use registry::{ExtensionStateSnapshot, PackagePreview};

use archive::{unpack_zip, validate_entry_path};
use manifest::{validate_archive, ValidatedPackage};
use permissions::{
    apply_grant_additions, apply_grant_delta, effective_grant, has_missing_required, preview_diff,
    valid_profile,
};
use registry::Registry;
use serde_json::{Map, Value};
use std::collections::HashSet;
use std::fs;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, RwLock};
use std::time::{SystemTime, UNIX_EPOCH};

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn native_plugin_target() -> &'static str {
    #[cfg(target_os = "windows")]
    {
        "windows"
    }
    #[cfg(target_os = "android")]
    {
        "android"
    }
    #[cfg(not(any(target_os = "windows", target_os = "android")))]
    {
        "unsupported"
    }
}

pub struct ExtensionStore {
    root: PathBuf,
    /// 仅读取或切换内存快照，文件读取和运行时停机在锁外执行。
    state: RwLock<Arc<Registry>>,
    /// 写操作串行化锁：防止并发写丢更与配置/迁移竞争，读者永不获取此锁。
    write_lock: Mutex<()>,
    /// 同版本包会原地换目录。水合期间固定包文件，权限提交无需获取此写锁。
    package_files: RwLock<()>,
    #[cfg(test)]
    before_commit_hook: Mutex<Option<Arc<dyn Fn() + Send + Sync>>>,
}

impl ExtensionStore {
    pub fn open(root: PathBuf) -> Self {
        let mut reg = registry::load_registry(&root).unwrap_or_default();
        if let Err(err) = migration::recover_journal(&root, &mut reg) {
            eprintln!("[extensions] 插件事务恢复失败，进入安全模式: {err}");
            reg.safe_mode = true;
        } else if registry::apply_boot_recovery(&mut reg) {
            let _ = registry::save_registry(&root, &reg);
        }
        Self {
            root,
            state: RwLock::new(Arc::new(reg)),
            write_lock: Mutex::new(()),
            package_files: RwLock::new(()),
            #[cfg(test)]
            before_commit_hook: Mutex::new(None),
        }
    }

    fn begin_write(&self) -> Result<std::sync::MutexGuard<'_, ()>, String> {
        let guard = self.write_lock.lock().unwrap_or_else(|e| e.into_inner());
        if migration::journal_path(&self.root)
            .try_exists()
            .map_err(|e| e.to_string())?
        {
            return Err("MIGRATION_FAILED: 上次插件事务未恢复，请重启后重试".into());
        }
        Ok(guard)
    }

    fn snapshot_registry(&self) -> Arc<Registry> {
        Arc::clone(&*self.state.read().unwrap_or_else(|e| e.into_inner()))
    }

    fn swap_registry(&self, next: Registry) {
        let arc = Arc::new(next);
        let mut guard = self.state.write().unwrap_or_else(|e| e.into_inner());
        *guard = arc;
    }

    #[cfg(test)]
    fn run_before_commit_hook(&self) {
        let hook = self
            .before_commit_hook
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        if let Some(cb) = hook {
            cb();
        }
    }

    #[cfg(test)]
    pub(crate) fn set_before_commit_hook(&self, hook: Option<Arc<dyn Fn() + Send + Sync>>) {
        *self
            .before_commit_hook
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = hook;
    }

    /// 串行化写入：在 `write_lock` 内克隆当前快照、生成新状态、落盘注册表，
    /// 落盘成功后切换内存快照；若落盘失败则不污染内存状态。
    fn commit_registry_mutation<F>(&self, mutate: F) -> Result<(), String>
    where
        F: FnOnce(&mut Registry) -> Result<bool, String>,
    {
        let _write = self.begin_write()?;
        let base = self.snapshot_registry();
        let mut next = (*base).clone();
        let changed = mutate(&mut next)?;
        if !changed {
            return Ok(());
        }
        #[cfg(test)]
        self.run_before_commit_hook();
        registry::save_registry(&self.root, &next)?;
        self.swap_registry(next);
        Ok(())
    }

    pub fn get_state(&self, profile: &str) -> Result<ExtensionStateSnapshot, String> {
        if !valid_profile(profile) {
            return Err("INVALID_ARGUMENT: 无效档案标识".into());
        }
        let _files = self.package_files.read().unwrap_or_else(|e| e.into_inner());
        let reg = self.snapshot_registry();
        Ok(registry::hydrate_snapshot(&self.root, &reg, profile))
    }

    pub fn preview_bytes(
        &self,
        path_label: &str,
        bytes: &[u8],
        profile: &str,
    ) -> Result<PackagePreview, String> {
        if !valid_profile(profile) {
            return Err("INVALID_ARGUMENT: 无效档案标识".into());
        }
        let validated = validate_archive(unpack_zip(bytes)?)?;
        let reg = self.snapshot_registry();
        let prev = reg.packages.get(&validated.manifest.id);
        let grant = reg
            .permissions
            .get(profile)
            .and_then(|m| m.get(&validated.manifest.id));
        let diff = preview_diff(
            &validated.manifest,
            prev.map(|p| p.manifest.publisher.as_str()),
            grant,
        );
        Ok(PackagePreview {
            path: path_label.to_owned(),
            sha256: validated.sha256,
            manifest: validated.manifest,
            is_update: prev.is_some(),
            previous_version: prev.map(|p| p.version.clone()),
            added_permissions: diff.added_permissions,
            previously_revoked: diff.previously_revoked,
            requires_reconfirm: diff.requires_reconfirm,
        })
    }

    #[cfg(test)]
    pub fn install_bytes(
        &self,
        bytes: &[u8],
        profile: &str,
        granted_permissions: &[String],
        source: &str,
    ) -> Result<ExtensionStateSnapshot, String> {
        let pkg = validate_archive(unpack_zip(bytes)?)?;
        self.install_validated(pkg, profile, granted_permissions, source)
    }

    #[cfg(test)]
    pub(crate) fn install_bytes_with_hook(
        &self,
        bytes: &[u8],
        profile: &str,
        granted_permissions: &[String],
        source: &str,
        simulate_fail_stage: Option<&str>,
    ) -> Result<ExtensionStateSnapshot, String> {
        let pkg = validate_archive(unpack_zip(bytes)?)?;
        self.install_validated_with_hook(
            pkg,
            profile,
            granted_permissions,
            source,
            simulate_fail_stage,
        )
    }

    pub(crate) fn install_validated(
        &self,
        pkg: ValidatedPackage,
        profile: &str,
        granted_permissions: &[String],
        source: &str,
    ) -> Result<ExtensionStateSnapshot, String> {
        self.install_validated_with_hook(pkg, profile, granted_permissions, source, None)
    }

    fn install_validated_with_hook(
        &self,
        pkg: ValidatedPackage,
        profile: &str,
        granted_permissions: &[String],
        source: &str,
        simulate_fail_stage: Option<&str>,
    ) -> Result<ExtensionStateSnapshot, String> {
        if !valid_profile(profile) {
            return Err("INVALID_ARGUMENT: 无效档案标识".into());
        }
        {
            let _write = self.begin_write()?;
            let _files = self
                .package_files
                .write()
                .unwrap_or_else(|e| e.into_inner());
            let base = self.snapshot_registry();
            #[cfg(test)]
            self.run_before_commit_hook();
            let next = migration::execute_install_transaction(
                &self.root,
                &base,
                pkg,
                profile,
                granted_permissions,
                source,
                simulate_fail_stage,
            )?;
            self.swap_registry(next);
        }
        self.get_state(profile)
    }

    pub fn set_enabled(
        &self,
        plugin_id: &str,
        enabled: bool,
        profile: &str,
        granted_permissions: Option<&[String]>,
    ) -> Result<ExtensionStateSnapshot, String> {
        self.change_enabled(plugin_id, enabled, profile, granted_permissions, None)
    }

    pub fn apply_theme(
        &self,
        platform: &str,
        plugin_id: &str,
        profile: &str,
    ) -> Result<ExtensionStateSnapshot, String> {
        self.change_enabled(plugin_id, true, profile, None, Some(platform))
    }

    fn change_enabled(
        &self,
        plugin_id: &str,
        enabled: bool,
        profile: &str,
        granted_permissions: Option<&[String]>,
        theme_platform: Option<&str>,
    ) -> Result<ExtensionStateSnapshot, String> {
        if !valid_profile(profile) {
            return Err("INVALID_ARGUMENT: 无效档案标识".into());
        }
        self.commit_registry_mutation(|reg| {
            if let Some(platform) = theme_platform {
                reg.select_theme(platform, plugin_id)?;
                if manifest::builtin_slots(plugin_id).is_some() {
                    return Ok(true);
                }
            }
            let rec = reg
                .packages
                .get(plugin_id)
                .cloned()
                .ok_or("INVALID_ARGUMENT: 插件不存在")?;
            let now = now_secs();

            if let Some(perms) = granted_permissions {
                let entry = reg
                    .permissions
                    .entry(profile.to_owned())
                    .or_default()
                    .entry(plugin_id.to_owned())
                    .or_insert_with(|| PermissionGrant {
                        publisher: rec.manifest.publisher.clone(),
                        ..PermissionGrant::default()
                    });
                apply_grant_additions(&rec.manifest, entry, perms, now);
            }

            if enabled {
                let unsupported = manifest::unsupported_required_capabilities(&rec.manifest);
                if !unsupported.is_empty() {
                    return Err(format!("UNSUPPORTED_CAPABILITY: {}", unsupported.join(",")));
                }
                let grant = effective_grant(
                    &rec.manifest,
                    reg.permissions.get(profile).and_then(|m| m.get(plugin_id)),
                );
                if has_missing_required(&rec.manifest, &grant) {
                    return Err("PLUGIN_DENIED: 缺少或已撤销必需权限，请先重新确认授权".into());
                }
                reg.quarantined.remove(plugin_id);
            }

            if let Some(target) = reg.packages.get_mut(plugin_id) {
                target.enabled = enabled;
                target.generation = target.generation.saturating_add(1);
                if enabled {
                    target.pending_permission_review = false;
                }
                target.updated_at = now;
            }
            Ok(true)
        })?;
        self.get_state(profile)
    }

    pub fn update_permissions(
        &self,
        plugin_id: &str,
        profile: &str,
        granted: &[String],
        revoked: &[String],
    ) -> Result<ExtensionStateSnapshot, String> {
        if !valid_profile(profile) {
            return Err("INVALID_ARGUMENT: 无效档案标识".into());
        }
        self.commit_registry_mutation(|reg| {
            let rec = reg
                .packages
                .get(plugin_id)
                .cloned()
                .ok_or("INVALID_ARGUMENT: 插件不存在")?;
            let now = now_secs();
            let entry = reg
                .permissions
                .entry(profile.to_owned())
                .or_default()
                .entry(plugin_id.to_owned())
                .or_insert_with(|| PermissionGrant {
                    publisher: rec.manifest.publisher.clone(),
                    ..PermissionGrant::default()
                });
            let missing_required = apply_grant_delta(&rec.manifest, entry, granted, revoked, now);

            if let Some(target) = reg.packages.get_mut(plugin_id) {
                target.generation = target.generation.saturating_add(1);
                if missing_required {
                    target.enabled = false;
                    target.pending_permission_review = true;
                } else {
                    target.pending_permission_review = false;
                }
            }
            Ok(true)
        })?;
        self.get_state(profile)
    }

    pub fn select_slot(
        &self,
        platform: &str,
        slot: &str,
        plugin_id: Option<&str>,
        profile: &str,
    ) -> Result<ExtensionStateSnapshot, String> {
        if !valid_profile(profile) || !matches!(platform, "desktop" | "mobile") {
            return Err("INVALID_ARGUMENT: 无效平台或档案".into());
        }
        if manifest::slot_required_permission(slot).is_none() {
            return Err(format!("INVALID_ARGUMENT: 未知槽位 ({slot})"));
        }
        let surface = match (slot, platform) {
            ("policy.next", "desktop") => "windows",
            ("policy.next", "mobile") => "android",
            _ => platform,
        };
        if !manifest::capability_implemented("slots", slot)
            || !manifest::supports_slot_surface(slot, surface)
        {
            return Err(format!(
                "UNSUPPORTED_CAPABILITY: 槽位 {slot} 在 {platform} 尚无宿主挂点"
            ));
        }
        let value = plugin_id.unwrap_or("builtin").trim();
        let preset = manifest::builtin_slots(value)
            .is_some_and(|slots| slots.iter().any(|id| id == slot));
        if !value.is_empty() && value != "builtin" && !preset && !manifest::valid_plugin_id(value) {
            return Err("INVALID_ARGUMENT: 插件标识非法".into());
        }
        self.commit_registry_mutation(|reg| {
            let target_map = if platform == "desktop" {
                &mut reg.selections.desktop
            } else {
                &mut reg.selections.mobile
            };
            if value.is_empty() || value == "builtin" {
                target_map.remove(slot);
            } else {
                target_map.insert(slot.to_owned(), value.to_owned());
            }
            Ok(true)
        })?;
        self.get_state(profile)
    }

    pub fn set_scripts_enabled(
        &self,
        enabled: bool,
        profile: &str,
    ) -> Result<ExtensionStateSnapshot, String> {
        if !valid_profile(profile) {
            return Err("INVALID_ARGUMENT: 无效档案标识".into());
        }
        self.commit_registry_mutation(|reg| {
            reg.scripts_enabled = enabled;
            Ok(true)
        })?;
        self.get_state(profile)
    }

    pub(crate) fn quarantine_plugin(&self, plugin_id: &str, generation: u64) -> Result<(), String> {
        self.commit_registry_mutation(|reg| {
            let rec = reg
                .packages
                .get_mut(plugin_id)
                .filter(|rec| rec.generation == generation)
                .ok_or("STALE_INSTANCE")?;
            rec.enabled = false;
            rec.generation = rec.generation.saturating_add(1);
            reg.quarantined.insert(plugin_id.to_owned());
            Ok(true)
        })?;
        Ok(())
    }

    pub fn resolve_worker_launch(
        &self,
        profile: &str,
        plugin_id: &str,
        generation: u64,
    ) -> Result<(runtime::WorkerScript, HashSet<String>), String> {
        if !valid_profile(profile) {
            return Err("INVALID_ARGUMENT: 无效档案标识".into());
        }
        let reg = self.snapshot_registry();
        if reg.safe_mode {
            return Err("SAFE_MODE_ACTIVE".into());
        }
        if !reg.scripts_enabled {
            return Err("SCRIPTS_DISABLED".into());
        }
        if reg.quarantined.contains(plugin_id) {
            return Err("PLUGIN_QUARANTINED".into());
        }
        let rec = reg
            .packages
            .get(plugin_id)
            .ok_or_else(|| "PLUGIN_NOT_FOUND".to_string())?;
        if !rec.enabled || rec.generation != generation {
            return Err("STALE_INSTANCE".into());
        }
        let unsupported = manifest::unsupported_required_capabilities(&rec.manifest);
        if !unsupported.is_empty() {
            return Err(format!("UNSUPPORTED_CAPABILITY: {}", unsupported.join(",")));
        }
        if !rec
            .manifest
            .targets
            .iter()
            .any(|target| target == native_plugin_target())
        {
            return Err("UNSUPPORTED_TARGET".into());
        }
        let worker_path = rec
            .manifest
            .entry
            .as_ref()
            .and_then(|e| e.worker.as_deref())
            .ok_or_else(|| "NO_WORKER_ENTRY".to_string())?;
        let norm_worker = validate_entry_path(worker_path)
            .map_err(|_| "INVALID_MANIFEST: 非法脚本入口路径".to_string())?;
        if !norm_worker.starts_with("scripts/") || !norm_worker.ends_with(".js") {
            return Err("INVALID_MANIFEST: entry.worker 必须位于 scripts/*.js".into());
        }
        let pkg_dir = registry::package_dir(&self.root, &rec.id, &rec.version);
        let script = runtime::WorkerScript::Installed(pkg_dir.join(norm_worker));
        let grant = effective_grant(
            &rec.manifest,
            reg.permissions.get(profile).and_then(|m| m.get(plugin_id)),
        );
        if has_missing_required(&rec.manifest, &grant) {
            return Err("PLUGIN_DENIED: 当前档案缺少必需授权".into());
        }
        let granted = grant.granted.into_iter().collect();
        Ok((script, granted))
    }

    pub fn set_safe_mode(
        &self,
        enabled: bool,
        profile: &str,
    ) -> Result<ExtensionStateSnapshot, String> {
        if !valid_profile(profile) {
            return Err("INVALID_ARGUMENT: 无效档案标识".into());
        }
        self.commit_registry_mutation(|reg| {
            reg.safe_mode = enabled;
            if !enabled {
                reg.boot_pending = false;
            }
            Ok(true)
        })?;
        self.get_state(profile)
    }

    pub fn mark_healthy(&self) -> Result<(), String> {
        if !self.snapshot_registry().boot_pending {
            return Ok(());
        }
        self.commit_registry_mutation(|reg| {
            if !reg.boot_pending {
                return Ok(false);
            }
            reg.boot_pending = false;
            Ok(true)
        })?;
        Ok(())
    }

    pub fn restore_defaults(
        &self,
        platform: Option<&str>,
        profile: &str,
    ) -> Result<ExtensionStateSnapshot, String> {
        if !valid_profile(profile) {
            return Err("INVALID_ARGUMENT: 无效档案标识".into());
        }
        self.commit_registry_mutation(|reg| {
            match platform {
                Some("desktop") => reg.selections.desktop.clear(),
                Some("mobile") => reg.selections.mobile.clear(),
                _ => {
                    reg.selections.desktop.clear();
                    reg.selections.mobile.clear();
                }
            }
            Ok(true)
        })?;
        self.get_state(profile)
    }

    pub fn uninstall(
        &self,
        plugin_id: &str,
        profile: &str,
        remove_config: bool,
    ) -> Result<ExtensionStateSnapshot, String> {
        if !valid_profile(profile) {
            return Err("INVALID_ARGUMENT: 无效档案标识".into());
        }
        if !manifest::valid_plugin_id(plugin_id) {
            return Err("INVALID_ARGUMENT: 插件标识非法".into());
        }
        {
            let _write = self.begin_write()?;
            let _files = self
                .package_files
                .write()
                .unwrap_or_else(|e| e.into_inner());
            let base = self.snapshot_registry();
            let mut next = (*base).clone();
            let removed = next.packages.remove(plugin_id);
            next.quarantined.remove(plugin_id);
            next.selections.desktop.retain(|_, v| v != plugin_id);
            next.selections.mobile.retain(|_, v| v != plugin_id);
            // 先持久化并切换注册表，再清理磁盘包体和配置，避免注册表落盘失败导致包体已删
            registry::save_registry(&self.root, &next)?;
            self.swap_registry(next);
            if let Some(removed) = removed {
                let _ = fs::remove_dir_all(registry::package_dir(
                    &self.root,
                    plugin_id,
                    &removed.version,
                ));
                let _ = fs::remove_dir(self.root.join("packages").join(plugin_id));
            }
            if remove_config {
                config::remove_config_dir(&self.root, profile, plugin_id);
            }
        }
        self.get_state(profile)
    }

    pub fn set_config(
        &self,
        plugin_id: &str,
        profile: &str,
        values: Map<String, Value>,
    ) -> Result<ConfigRecord, String> {
        if !valid_profile(profile) {
            return Err("INVALID_ARGUMENT: 无效档案标识".into());
        }
        if !manifest::valid_plugin_id(plugin_id) {
            return Err("INVALID_ARGUMENT: 插件标识非法".into());
        }
        // 通过 write_lock 与安装迁移、卸载和并发配置写入串行化，但完全不持有 state 读锁
        let _write = self.begin_write()?;
        let reg = self.snapshot_registry();
        let rec = reg
            .packages
            .get(plugin_id)
            .ok_or("INVALID_ARGUMENT: 插件不存在")?;
        let next = ConfigRecord {
            schema_version: rec.manifest.config.schema_version.max(1),
            values,
        };
        config::write_config(&self.root, profile, plugin_id, &next)?;
        Ok(next)
    }

    #[cfg(test)]
    pub(crate) fn mutate_registry_for_test(&self, persist: bool, f: impl FnOnce(&mut Registry)) {
        let _write = self.write_lock.lock().unwrap_or_else(|e| e.into_inner());
        let mut next = (*self.snapshot_registry()).clone();
        f(&mut next);
        if persist {
            registry::save_registry(&self.root, &next).unwrap();
        }
        self.swap_registry(next);
    }

    #[cfg(test)]
    pub(crate) fn root_path(&self) -> &std::path::Path {
        &self.root
    }
}
