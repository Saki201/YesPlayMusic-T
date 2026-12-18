//! 插件权限授权模型：按 `(pluginId, publisher, profile)` 绑定授权与显式撤销。

use crate::extensions::manifest::{self, PluginManifest};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

pub fn valid_profile(profile: &str) -> bool {
    if profile == "guest" {
        return true;
    }
    let Some((kind, id)) = profile.split_once('-') else {
        return false;
    };
    matches!(kind, "account" | "username")
        && !id.is_empty()
        && id.len() <= 20
        && id.bytes().all(|b| b.is_ascii_digit())
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PermissionGrant {
    pub publisher: String,
    #[serde(default)]
    pub granted: BTreeSet<String>,
    #[serde(default)]
    pub revoked: BTreeSet<String>,
    pub updated_at: u64,
}

pub(crate) struct PreviewPermissionDiff {
    pub added_permissions: Vec<String>,
    pub previously_revoked: Vec<String>,
    pub requires_reconfirm: bool,
}

pub(crate) struct InstallGrantPlan {
    pub effective_granted: BTreeSet<String>,
    pub next_revoked: BTreeSet<String>,
    pub missing_required: Vec<String>,
}

pub(crate) fn effective_grant(
    manifest: &PluginManifest,
    grant: Option<&PermissionGrant>,
) -> PermissionGrant {
    let Some(grant) = grant.filter(|grant| grant.publisher == manifest.publisher) else {
        return PermissionGrant {
            publisher: manifest.publisher.clone(),
            ..PermissionGrant::default()
        };
    };
    PermissionGrant {
        granted: grant
            .granted
            .iter()
            .filter(|permission| {
                (manifest.permissions.contains(permission)
                    || manifest.optional_permissions.contains(permission))
                    && manifest::capability_supports_manifest(
                        "permissions",
                        permission,
                        manifest,
                        true,
                    )
                    && !grant.revoked.contains(permission.as_str())
            })
            .cloned()
            .collect(),
        ..grant.clone()
    }
}

pub(crate) fn has_missing_required(manifest: &PluginManifest, grant: &PermissionGrant) -> bool {
    manifest
        .permissions
        .iter()
        .any(|permission| !grant.granted.contains(permission) || grant.revoked.contains(permission))
}

pub(crate) fn preview_diff(
    manifest: &PluginManifest,
    previous_publisher: Option<&str>,
    existing_grant: Option<&PermissionGrant>,
) -> PreviewPermissionDiff {
    let publisher_changed = previous_publisher
        .map(|prev| prev != manifest.publisher)
        .unwrap_or(false);
    let added_permissions: Vec<String> = manifest
        .permissions
        .iter()
        .filter(|perm| {
            publisher_changed
                || !existing_grant
                    .map(|g| g.granted.contains(perm.as_str()))
                    .unwrap_or(false)
        })
        .cloned()
        .collect();
    let previously_revoked: Vec<String> = manifest
        .permissions
        .iter()
        .chain(&manifest.optional_permissions)
        .filter(|perm| {
            existing_grant
                .map(|g| g.revoked.contains(perm.as_str()))
                .unwrap_or(false)
        })
        .cloned()
        .collect();
    let requires_reconfirm = previous_publisher.is_some()
        && (publisher_changed || !added_permissions.is_empty() || !previously_revoked.is_empty());
    PreviewPermissionDiff {
        added_permissions,
        previously_revoked,
        requires_reconfirm,
    }
}

pub(crate) fn plan_install_grants(
    manifest: &PluginManifest,
    requested_permissions: &[String],
    existing_grant: Option<&PermissionGrant>,
) -> InstallGrantPlan {
    let prev_revoked = existing_grant
        .map(|g| g.revoked.clone())
        .unwrap_or_default();
    let requested_set: BTreeSet<String> = requested_permissions.iter().cloned().collect();
    let all_declared: BTreeSet<String> = manifest
        .permissions
        .iter()
        .chain(&manifest.optional_permissions)
        .cloned()
        .collect();
    let effective_granted: BTreeSet<String> = requested_set
        .intersection(&all_declared)
        .filter(|permission| {
            manifest::capability_supports_manifest("permissions", permission, manifest, true)
        })
        .cloned()
        .collect();
    let missing_required: Vec<String> = manifest
        .permissions
        .iter()
        .filter(|p| !effective_granted.contains(p.as_str()))
        .cloned()
        .collect();
    let mut next_revoked = prev_revoked;
    for granted in &effective_granted {
        next_revoked.remove(granted);
    }
    InstallGrantPlan {
        effective_granted,
        next_revoked,
        missing_required,
    }
}

pub(crate) fn compute_update_pending_review(
    previous_publisher: &str,
    manifest: &PluginManifest,
    existing_grant: Option<&PermissionGrant>,
    requested_permissions: &[String],
    missing_required: &[String],
) -> bool {
    let publisher_changed = previous_publisher != manifest.publisher;
    let expanded_required = manifest.permissions.iter().any(|p| {
        publisher_changed
            || !existing_grant
                .map(|g| g.granted.contains(p.as_str()))
                .unwrap_or(false)
    });
    !missing_required.is_empty() || (expanded_required && requested_permissions.is_empty())
}

pub(crate) fn apply_grant_additions(
    manifest: &PluginManifest,
    entry: &mut PermissionGrant,
    granted: &[String],
    now: u64,
) {
    *entry = effective_grant(manifest, Some(entry));
    let allowed: BTreeSet<&str> = manifest
        .permissions
        .iter()
        .chain(&manifest.optional_permissions)
        .map(String::as_str)
        .collect();
    for permission in granted {
        if allowed.contains(permission.as_str())
            && manifest::capability_supports_manifest("permissions", permission, manifest, true)
        {
            entry.granted.insert(permission.clone());
            entry.revoked.remove(permission);
        }
    }
    entry.updated_at = now;
}

pub(crate) fn apply_grant_delta(
    manifest: &PluginManifest,
    entry: &mut PermissionGrant,
    granted: &[String],
    revoked: &[String],
    now: u64,
) -> bool {
    *entry = effective_grant(manifest, Some(entry));
    let allowed: BTreeSet<&str> = manifest
        .permissions
        .iter()
        .chain(&manifest.optional_permissions)
        .map(String::as_str)
        .collect();
    for permission in granted {
        if allowed.contains(permission.as_str())
            && manifest::capability_supports_manifest("permissions", permission, manifest, true)
        {
            entry.granted.insert(permission.clone());
            entry.revoked.remove(permission);
        }
    }
    for permission in revoked {
        if allowed.contains(permission.as_str()) {
            entry.granted.remove(permission);
            entry.revoked.insert(permission.clone());
        }
    }
    entry.updated_at = now;
    has_missing_required(manifest, entry)
}
