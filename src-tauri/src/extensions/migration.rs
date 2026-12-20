//! 插件安装与更新事务引擎：暂存目录写入、同版本备份切换、配置副本迁移、失败即时回滚与启动崩溃恢复。

use crate::extensions::archive::validate_entry_path;
use crate::extensions::config::{self, ConfigRecord};
use crate::extensions::manifest::{migrate_config_copy, valid_plugin_id, ValidatedPackage};
use crate::extensions::permissions::{
    compute_update_pending_review, plan_install_grants, valid_profile, PermissionGrant,
};
use crate::extensions::registry::{self, InstalledRecord, Registry};
use crate::settings::atomic_write_bytes;
use base64::engine::general_purpose::STANDARD as BASE64;
use base64::Engine;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn is_safe_segment(seg: &str) -> bool {
    !seg.is_empty()
        && seg != "."
        && seg != ".."
        && !seg.contains(['/', '\\', ':', '\0'])
        && seg.bytes().all(|b| b >= 0x20 && b != 0x7f)
}

fn is_safe_version_dir(version: &str) -> bool {
    semver::Version::parse(version).is_ok() && is_safe_segment(version)
}

fn rename_with_retry(from: &Path, to: &Path) -> Result<(), String> {
    let mut last_err = None;
    for attempt in 0..4 {
        match fs::rename(from, to) {
            Ok(()) => return Ok(()),
            Err(err) => {
                last_err = Some(err);
                if attempt < 3 {
                    std::thread::sleep(Duration::from_millis(15 * (attempt + 1)));
                }
            }
        }
    }
    Err(format!(
        "切换插件目录失败: {}",
        last_err
            .map(|e| e.to_string())
            .unwrap_or_else(|| "unknown".into())
    ))
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct UpdateJournal {
    pub plugin_id: String,
    pub profile: String,
    #[serde(default)]
    pub previous_version: Option<String>,
    #[serde(default)]
    pub previous_record: Option<InstalledRecord>,
    #[serde(default)]
    pub previous_config: Option<ConfigRecord>,
    /// 旧配置文件的原始字节（Base64），用于无损回滚；兼容老版本日志缺省时退回 `previous_config`。
    #[serde(default)]
    pub previous_config_raw_b64: Option<String>,
    /// 事务前是否已有配置文件，用于区分“回滚恢复旧文件”与“回滚清理新创建文件”。
    #[serde(default)]
    pub had_previous_config: Option<bool>,
    /// 事务前 `(profile, pluginId)` 的授权记录，用于失败/崩溃时同步回滚权限。
    #[serde(default)]
    pub previous_grant: Option<PermissionGrant>,
    /// 标记日志是否追踪权限回滚（老版本日志默认 false）。
    #[serde(default)]
    pub track_previous_grant: bool,
    pub target_version: String,
    /// 本次事务暂存目录相对 `staging/` 的安全单段目录名。
    #[serde(default)]
    pub staging_tx_name: Option<String>,
    /// 同版本重装/覆盖时，旧包备份位于 `staging/{staging_tx_name}/backup`。
    #[serde(default)]
    pub has_package_backup: bool,
    pub stage: String,
}

pub(crate) fn staging_root(root: &Path) -> PathBuf {
    root.join("staging")
}

pub(crate) fn journal_path(root: &Path) -> PathBuf {
    staging_root(root).join("tx.json")
}

fn write_journal(root: &Path, journal: &UpdateJournal) -> Result<(), String> {
    let bytes = serde_json::to_vec(journal).map_err(|e| e.to_string())?;
    atomic_write_bytes(&journal_path(root), &bytes)
}

fn write_package_files_staged(dir: &Path, files: &BTreeMap<String, Vec<u8>>) -> Result<(), String> {
    if dir.exists() {
        fs::remove_dir_all(dir).map_err(|e| format!("清理暂存包目录失败: {e}"))?;
    }
    fs::create_dir_all(dir).map_err(|e| format!("创建暂存包目录失败: {e}"))?;
    for (rel, content) in files {
        let norm = validate_entry_path(rel)?;
        let target = dir.join(&norm);
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("创建插件目录失败: {e}"))?;
        }
        atomic_write_bytes(&target, content)?;
    }
    Ok(())
}

fn cleanup_staging_tx(root: &Path, tx_name: Option<&str>) {
    if let Some(name) = tx_name.filter(|s| is_safe_segment(s)) {
        let _ = fs::remove_dir_all(staging_root(root).join(name));
    }
}

fn cleanup_orphan_staging_dirs(root: &Path) {
    let Ok(entries) = fs::read_dir(staging_root(root)) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name_str) = name.to_str() else {
            continue;
        };
        if name_str.starts_with("tx-") && entry.path().is_dir() {
            let _ = fs::remove_dir_all(entry.path());
        }
    }
}

fn rollback_filesystem_from_journal(root: &Path, tx: &UpdateJournal) -> Result<(), String> {
    if !valid_plugin_id(&tx.plugin_id)
        || !valid_profile(&tx.profile)
        || !is_safe_version_dir(&tx.target_version)
    {
        return Err("事务日志中的插件标识或版本无效".into());
    }

    // 1. 回滚配置文件
    if let Some(b64) = &tx.previous_config_raw_b64 {
        let raw = BASE64.decode(b64).map_err(|e| e.to_string())?;
        config::restore_raw_config_bytes(root, &tx.profile, &tx.plugin_id, Some(&raw))?;
    } else if tx.had_previous_config == Some(false) {
        config::restore_raw_config_bytes(root, &tx.profile, &tx.plugin_id, None)?;
    } else if let Some(prev_cfg) = &tx.previous_config {
        config::write_config(root, &tx.profile, &tx.plugin_id, prev_cfg)?;
    }

    // 2. 回滚目标包目录（同版本从 backup 恢复，新版本/首装删除目标目录）
    let target_dir = registry::package_dir(root, &tx.plugin_id, &tx.target_version);
    let backup_dir = tx
        .has_package_backup
        .then(|| {
            tx.staging_tx_name
                .as_deref()
                .filter(|s| is_safe_segment(s))
                .map(|name| staging_root(root).join(name).join("backup"))
        })
        .flatten();

    if let Some(backup) = backup_dir {
        if backup.try_exists().map_err(|e| e.to_string())? {
            if target_dir.try_exists().map_err(|e| e.to_string())? {
                fs::remove_dir_all(&target_dir).map_err(|e| e.to_string())?;
            }
            if let Some(parent) = target_dir.parent() {
                fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            }
            rename_with_retry(&backup, &target_dir)?;
        }
    } else if tx.previous_version.as_deref() != Some(tx.target_version.as_str()) {
        if target_dir.try_exists().map_err(|e| e.to_string())? {
            fs::remove_dir_all(&target_dir).map_err(|e| e.to_string())?;
        }
        if tx.previous_record.is_none() {
            let _ = fs::remove_dir(root.join("packages").join(&tx.plugin_id));
        }
    }
    Ok(())
}

fn rollback_registry_from_journal(reg: &mut Registry, tx: &UpdateJournal) {
    if let Some(prev_rec) = &tx.previous_record {
        reg.packages.insert(tx.plugin_id.clone(), prev_rec.clone());
    } else {
        reg.packages.remove(&tx.plugin_id);
    }

    if tx.track_previous_grant {
        if let Some(prev_grant) = &tx.previous_grant {
            reg.permissions
                .entry(tx.profile.clone())
                .or_default()
                .insert(tx.plugin_id.clone(), prev_grant.clone());
        } else if let Some(profile_grants) = reg.permissions.get_mut(&tx.profile) {
            profile_grants.remove(&tx.plugin_id);
        }
    }
}

/// 配置、包和注册表全部恢复后才能清除日志。失败时保留备份供下次启动重试。
pub(crate) fn recover_journal(root: &Path, reg: &mut Registry) -> Result<(), String> {
    let jp = journal_path(root);
    let bytes = match fs::read(&jp) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            cleanup_orphan_staging_dirs(root);
            return Ok(());
        }
        Err(e) => return Err(e.to_string()),
    };
    let tx: UpdateJournal = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
    if tx.stage != "committed" {
        rollback_registry_from_journal(reg, &tx);
        rollback_filesystem_from_journal(root, &tx)?;
        registry::save_registry(root, reg)?;
    }
    fs::remove_file(&jp).map_err(|e| e.to_string())?;
    cleanup_orphan_staging_dirs(root);
    Ok(())
}

fn abort_transaction(
    root: &Path,
    journal: &UpdateJournal,
    restore_registry_disk: Option<&Registry>,
) {
    let rollback = rollback_filesystem_from_journal(root, journal).and_then(|()| {
        if let Some(base_reg) = restore_registry_disk {
            registry::save_registry(root, base_reg)?;
        }
        fs::remove_file(journal_path(root)).map_err(|e| e.to_string())
    });
    match rollback {
        Ok(()) => cleanup_staging_tx(root, journal.staging_tx_name.as_deref()),
        Err(err) => eprintln!("[extensions] 插件回滚待恢复: {err}"),
    }
}

/// 在不修改 `base_reg` 的前提下执行完整安装/更新事务：
/// 1. 在副本上完成配置迁移与授权计算；
/// 2. 写入隔离暂存目录并记录事务日志；
/// 3. 切换包目录（同版本先备份旧包）并写入配置；
/// 4. 原子落盘 `registry.json`，任一步失败即完整回滚磁盘与配置，绝不污染内存状态。
pub(crate) fn execute_install_transaction(
    root: &Path,
    base_reg: &Registry,
    pkg: ValidatedPackage,
    profile: &str,
    granted_permissions: &[String],
    source: &str,
    simulate_fail_stage: Option<&str>,
) -> Result<Registry, String> {
    if !valid_profile(profile) {
        return Err("INVALID_ARGUMENT: 无效档案标识".into());
    }
    let id = pkg.manifest.id.clone();
    if !valid_plugin_id(&id) || !is_safe_version_dir(&pkg.manifest.version) {
        return Err("INVALID_MANIFEST: 插件标识或版本目录名非法".into());
    }

    let now = now_secs();
    let prev = base_reg.packages.get(&id).cloned();
    let existing_grant = base_reg
        .permissions
        .get(profile)
        .and_then(|m| m.get(&id))
        .cloned();
    let grant_plan =
        plan_install_grants(&pkg.manifest, granted_permissions, existing_grant.as_ref());

    // 在触碰任何目标目录前先读取旧配置并在内存副本上执行迁移，迁移失败零副作用。
    let previous_config_raw = config::read_raw_config_bytes(root, profile, &id)?;
    let had_previous_config = previous_config_raw.is_some();
    let (previous_config, new_cfg) = if let Some(previous) = &prev {
        let old_cfg = config::read_config(
            root,
            profile,
            &id,
            &previous.manifest.config.defaults,
            previous.manifest.config.schema_version,
        );
        let (new_schema, new_values) = migrate_config_copy(
            old_cfg.schema_version,
            &old_cfg.values,
            &pkg.manifest.config,
        )?;
        (
            Some(old_cfg),
            ConfigRecord {
                schema_version: new_schema,
                values: new_values,
            },
        )
    } else {
        (
            None,
            ConfigRecord {
                schema_version: pkg.manifest.config.schema_version.max(1),
                values: pkg.manifest.config.defaults.clone(),
            },
        )
    };

    // 1. 先在独立暂存目录落盘全部新包文件，不触碰正在被并发读取的 packages/ 目录。
    let tx_name = format!("tx-{}-{:016x}", now, rand::random::<u64>());
    let tx_dir = staging_root(root).join(&tx_name);
    let staged_pkg_dir = tx_dir.join("pkg");
    if let Err(err) = write_package_files_staged(&staged_pkg_dir, &pkg.files) {
        let _ = fs::remove_dir_all(&tx_dir);
        return Err(err);
    }

    let same_version_replace = prev
        .as_ref()
        .is_some_and(|p| p.version == pkg.manifest.version);
    let mut journal = UpdateJournal {
        plugin_id: id.clone(),
        profile: profile.to_owned(),
        previous_version: prev.as_ref().map(|p| p.version.clone()),
        previous_record: prev.clone(),
        previous_config,
        previous_config_raw_b64: previous_config_raw.as_ref().map(|b| BASE64.encode(b)),
        had_previous_config: Some(had_previous_config),
        previous_grant: existing_grant.clone(),
        track_previous_grant: true,
        target_version: pkg.manifest.version.clone(),
        staging_tx_name: Some(tx_name.clone()),
        has_package_backup: same_version_replace,
        stage: "staged".into(),
    };
    if let Err(err) = write_journal(root, &journal) {
        let _ = fs::remove_dir_all(&tx_dir);
        return Err(err);
    }

    // 2. 切换目标包目录（同版本覆盖先备份旧目录；新版本/首装直接原子移入）。
    let target_dir = registry::package_dir(root, &id, &pkg.manifest.version);
    if let Some(parent) = target_dir.parent() {
        if let Err(err) = fs::create_dir_all(parent) {
            abort_transaction(root, &journal, None);
            return Err(format!("创建插件父目录失败: {err}"));
        }
    }
    if same_version_replace {
        let backup_dir = tx_dir.join("backup");
        if target_dir.exists() {
            if let Err(err) = rename_with_retry(&target_dir, &backup_dir) {
                abort_transaction(root, &journal, None);
                return Err(err);
            }
        }
        if let Err(err) = rename_with_retry(&staged_pkg_dir, &target_dir) {
            abort_transaction(root, &journal, None);
            return Err(err);
        }
    } else {
        if target_dir.exists() {
            if let Err(err) = fs::remove_dir_all(&target_dir) {
                abort_transaction(root, &journal, None);
                return Err(format!("清理目标包目录失败: {err}"));
            }
        }
        if let Err(err) = rename_with_retry(&staged_pkg_dir, &target_dir) {
            abort_transaction(root, &journal, None);
            return Err(err);
        }
    }

    if simulate_fail_stage == Some("after_stage") {
        abort_transaction(root, &journal, None);
        return Err("MIGRATION_FAILED: 模拟更新在暂存后中断，已恢复旧版".into());
    }

    // 3. 写入迁移后（或初始）配置。
    if let Err(err) = config::write_config(root, profile, &id, &new_cfg) {
        abort_transaction(root, &journal, None);
        return Err(err);
    }
    if simulate_fail_stage == Some("after_config") {
        abort_transaction(root, &journal, None);
        return Err("MIGRATION_FAILED: 模拟配置写入后中断，已恢复旧版".into());
    }

    // 4. 在注册表副本上构建新记录与新授权（绝不直接改写 live state）。
    let mut next_reg = base_reg.clone();
    if let Some(previous) = &prev {
        let pending_review = compute_update_pending_review(
            &previous.manifest.publisher,
            &pkg.manifest,
            existing_grant.as_ref(),
            granted_permissions,
            &grant_plan.missing_required,
        );
        let next_enabled = previous.enabled && !pending_review;
        let updated_rec = InstalledRecord {
            id: id.clone(),
            version: pkg.manifest.version.clone(),
            sha256: pkg.sha256,
            asset_hashes: pkg.asset_hashes,
            manifest: pkg.manifest.clone(),
            enabled: next_enabled,
            generation: previous.generation.saturating_add(1),
            installed_at: previous.installed_at,
            updated_at: now,
            source: source.to_owned(),
            pending_permission_review: pending_review,
        };
        next_reg.packages.insert(id.clone(), updated_rec);
        if !granted_permissions.is_empty() || existing_grant.is_none() {
            next_reg
                .permissions
                .entry(profile.to_owned())
                .or_default()
                .insert(
                    id.clone(),
                    PermissionGrant {
                        publisher: pkg.manifest.publisher,
                        granted: grant_plan.effective_granted,
                        revoked: grant_plan.next_revoked,
                        updated_at: now,
                    },
                );
        }
    } else {
        // 首次安装：默认禁用态，绝不抢占槽位
        next_reg.packages.insert(
            id.clone(),
            InstalledRecord {
                id: id.clone(),
                version: pkg.manifest.version.clone(),
                sha256: pkg.sha256,
                asset_hashes: pkg.asset_hashes,
                manifest: pkg.manifest.clone(),
                enabled: false,
                generation: 1,
                installed_at: now,
                updated_at: now,
                source: source.to_owned(),
                pending_permission_review: !grant_plan.missing_required.is_empty(),
            },
        );
        next_reg
            .permissions
            .entry(profile.to_owned())
            .or_default()
            .insert(
                id.clone(),
                PermissionGrant {
                    publisher: pkg.manifest.publisher,
                    granted: grant_plan.effective_granted,
                    revoked: grant_plan.next_revoked,
                    updated_at: now,
                },
            );
    }

    // 5. 标记日志进入 switched 阶段。
    journal.stage = "switched".into();
    if let Err(err) = write_journal(root, &journal) {
        abort_transaction(root, &journal, None);
        return Err(err);
    }

    if simulate_fail_stage == Some("after_switch") {
        abort_transaction(root, &journal, Some(base_reg));
        return Err("MIGRATION_FAILED: 新版本启动健康检查失败，已自动回滚旧版".into());
    }

    if simulate_fail_stage == Some("before_save_registry") {
        abort_transaction(root, &journal, None);
        return Err("INSTALL_COMMIT_FAILED: 模拟注册表落盘失败，已回滚".into());
    }

    // 6. 原子落盘新注册表；若落盘失败则立即回滚包目录与配置。
    if let Err(err) = registry::save_registry(root, &next_reg) {
        abort_transaction(root, &journal, None);
        return Err(err);
    }

    if simulate_fail_stage == Some("crash_after_save_registry") {
        // 保留未提交的 tx.json 与 backup 供冷启动 recover_journal 验证崩溃恢复。
        return Err("MIGRATION_FAILED: 模拟落盘后进程崩溃".into());
    }

    // 日志删除是提交点。删除失败时不向调用方确认成功，也不能提前销毁备份。
    if let Err(err) = fs::remove_file(journal_path(root)) {
        abort_transaction(root, &journal, Some(base_reg));
        return Err(format!("提交插件事务失败: {err}"));
    }
    cleanup_staging_tx(root, Some(&tx_name));
    if let Some(previous) = prev {
        if previous.version != pkg.manifest.version {
            let _ = fs::remove_dir_all(registry::package_dir(root, &id, &previous.version));
        }
    }

    Ok(next_reg)
}
