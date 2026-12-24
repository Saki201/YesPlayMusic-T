//! 插件清单、声明式视图 AST、主题 Token 与配置迁移规则校验。
//!
//! 基础协议与主题引擎扩展共用 `contracts/plugins/` 下的跨端定义。

use crate::extensions::archive::{validate_entry_path, ArchiveContents};
use crate::extensions::assets::ThemeAssets;
use crate::extensions::theme_engine;
use semver::Version;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::{BTreeMap, HashSet};
use std::sync::OnceLock;

pub const HOST_SDK_VERSION: u32 = 3;
pub const MAX_TREE_DEPTH: usize = 8;
pub const MAX_NODES: usize = 96;
pub const MAX_SCRIPT_BYTES: usize = 262_144;

pub const ALLOWED_TARGETS: &[&str] = &["windows", "android", "web"];

fn capability_registry() -> &'static Value {
    static REGISTRY: OnceLock<Value> = OnceLock::new();
    REGISTRY.get_or_init(|| {
        serde_json::from_str(include_str!("../../../contracts/plugins/host-capabilities.v1.json"))
            .expect("host capability registry must be valid JSON")
    })
}

pub fn capability_implemented(kind: &str, id: &str) -> bool {
    matches!(
        capability_registry()[kind][id]["status"].as_str(),
        Some("implemented" | "partial" | "runtime-gated")
    )
}

pub fn capability_known(kind: &str, id: &str) -> bool {
    capability_registry()[kind][id].is_object()
}

pub fn capability_supports_manifest(
    kind: &str,
    id: &str,
    manifest: &PluginManifest,
    runtime_available: bool,
) -> bool {
    let capability = &capability_registry()[kind][id];
    let Some(status) = capability["status"].as_str() else {
        return false;
    };
    if !matches!(status, "implemented" | "partial" | "runtime-gated")
        || (status == "runtime-gated" && !runtime_available)
    {
        return false;
    }
    if kind == "permissions" {
        if id == "visualization.read" && manifest.manifest_version < 2 {
            return false;
        }
        if manifest.manifest_version >= 2 {
            if let Some(engine) = &manifest.theme_engine {
                if (id == "ui.layout.replace" && engine["layout"].is_object())
                    || (id == "playback.read" && engine["ambient"]["enabled"] == true)
                {
                    return true;
                }
            }
        }
    }
    let has_view = manifest.contributes.iter().any(|contribution| {
        (slot_required_permission(&contribution.slot) == Some("ui.player.replace")
            || (manifest.manifest_version == 3 && contribution.slot == "client.interface"))
            && contribution.view.is_some()
    });
    let has_theme = manifest
        .contributes
        .iter()
        .any(|contribution| contribution.slot == "theme.tokens");
    let has_script = manifest
        .entry
        .as_ref()
        .and_then(|entry| entry.worker.as_ref())
        .is_some();
    capability["surfaces"]
        .as_array()
        .is_some_and(|surfaces| {
            (surfaces.iter().any(|surface| surface == "client-layout")
                && manifest.contributes.iter().any(|c| c.slot.starts_with("client.")))
                || (has_view && surfaces.iter().any(|surface| surface == "declarative-view"))
                || (has_theme && surfaces.iter().any(|surface| surface == "theme-tokens"))
                || (has_script && surfaces.iter().any(|surface| surface == "script"))
        })
}

#[cfg(test)]
pub fn host_capabilities(runtime_available: bool) -> Value {
    let mut capabilities = capability_registry().clone();
    if !runtime_available {
        for kind in ["slots", "permissions"] {
            if let Some(entries) = capabilities[kind].as_object_mut() {
                for entry in entries.values_mut() {
                    if entry["status"] == "runtime-gated" {
                        entry["status"] = Value::String("unavailable".into());
                    }
                }
            }
        }
    }
    capabilities
}

pub fn supports_slot_surface(slot: &str, surface: &str) -> bool {
    capability_registry()["slots"][slot]["surfaces"]
        .as_array()
        .is_some_and(|surfaces| surfaces.iter().any(|item| item == surface))
}

fn matches_target(targets: &[String], contribution: &Contribution) -> bool {
    let registry = capability_registry();
    targets.iter().any(|target| {
        registry["targetPlatforms"][target].as_array().is_some_and(|layouts| {
            layouts.iter().filter_map(Value::as_str).any(|layout| {
                let surface = if contribution.slot == "policy.next" { target.as_str() } else { layout };
                contribution.platform.as_deref().is_none_or(|platform| platform == layout)
                    && supports_slot_surface(&contribution.slot, surface)
            })
        })
    })
}

pub fn unsupported_required_capabilities(manifest: &PluginManifest) -> Vec<String> {
    let mut unsupported = Vec::new();
    // 旧客户端写回的注册表可能丢失新字段。保留记录供更新或卸载，禁止启用残缺的主题。
    if theme_engine::validate_manifest(manifest).is_err() {
        unsupported.push("manifest:themeEngine".into());
    }
    for permission in &manifest.permissions {
        if !capability_supports_manifest("permissions", permission, manifest, true) {
            unsupported.push(format!("permission:{permission}"));
        }
    }
    for contribution in &manifest.contributes {
        if !capability_implemented("slots", &contribution.slot)
            || !matches_target(&manifest.targets, contribution)
        {
            unsupported.push(format!("slot:{}", contribution.slot));
        }
    }
    unsupported.sort();
    unsupported.dedup();
    unsupported
}

pub fn unsupported_optional_permissions(manifest: &PluginManifest) -> Vec<String> {
    manifest
        .optional_permissions
        .iter()
        .filter(|permission| {
            !capability_supports_manifest("permissions", permission, manifest, true)
        })
        .cloned()
        .collect()
}

// 与前端共用同一份主题白名单，包内不能声明选择器或任意 CSS。
fn theme_contract() -> &'static Value {
    static CONTRACT: OnceLock<Value> = OnceLock::new();
    CONTRACT.get_or_init(|| {
        serde_json::from_str(include_str!("../../../contracts/plugins/v1.json"))
            .expect("主题契约必须是合法 JSON")
    })
}

fn contains_string(list: &Value, value: &str) -> bool {
    list.as_array()
        .is_some_and(|items| items.iter().any(|item| item == value))
}

pub fn builtin_slots(id: &str) -> Option<&'static Vec<Value>> {
    theme_contract()["clientTheme"]["builtins"][id].as_array()
}

fn valid_fraction(value: &str) -> bool {
    let Some((whole, decimals)) = value.split_once('.') else {
        return matches!(value, "0" | "1");
    };
    (1..=3).contains(&decimals.len()) && match whole {
        "0" => decimals.bytes().all(|b| b.is_ascii_digit()),
        "1" => decimals.bytes().all(|b| b == b'0'),
        _ => false,
    }
}

fn valid_client_style(key: &str, value: &str) -> bool {
    let schema = &theme_contract()["clientTheme"];
    let kind = if let Some(option) = schema["options"].get(key) {
        if option.is_array() {
            return contains_string(option, value);
        }
        option
    } else {
        let Some((surface, property)) = key.split_once('.') else {
            return false;
        };
        if !contains_string(&schema["surfaces"], surface) {
            return false;
        }
        &schema["properties"][property]
    };
    match kind.as_str() {
        Some("opacity") => valid_fraction(value),
        Some("duration") => value.strip_suffix("ms").is_some_and(|ms| {
            (2..=3).contains(&ms.len()) && !ms.starts_with('0') && ms.bytes().all(|b| b.is_ascii_digit())
        }),
        Some("curve") => value.split(',').count() == 4
            && value.split(',').all(|part| valid_fraction(part.trim())),
        Some("color") => safe_color_value(value),
        Some("hex") => value.len() == 7 && value.starts_with('#') && safe_color_value(value),
        Some("radius") => {
            let spec = &schema["types"]["radius"];
            value == "0"
                || (safe_length_value(value)
                    && value
                        .strip_suffix(spec["unit"].as_str().unwrap())
                        .and_then(|n| n.parse::<f64>().ok())
                        .is_some_and(|n| n <= spec["max"].as_f64().unwrap()))
        }
        Some(name) => contains_string(&schema["types"][name], value),
        None => false,
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SdkRange {
    pub min: u32,
    pub max: u32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Contribution {
    pub slot: String,
    #[serde(default)]
    pub platform: Option<String>,
    #[serde(default)]
    pub scope: Option<String>,
    #[serde(default)]
    pub view: Option<String>,
    #[serde(default)]
    pub tokens: Option<String>,
    #[serde(default)]
    pub label: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConfigMigrationStep {
    pub from: u32,
    pub to: u32,
    #[serde(default)]
    pub rename: BTreeMap<String, String>,
    #[serde(default)]
    pub defaults: Map<String, Value>,
    #[serde(default)]
    pub require_keys: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConfigSpec {
    #[serde(default = "default_schema_version")]
    pub schema_version: u32,
    #[serde(default)]
    pub defaults: Map<String, Value>,
    #[serde(default)]
    pub migrations: Vec<ConfigMigrationStep>,
}

impl Default for ConfigSpec {
    fn default() -> Self {
        Self {
            schema_version: default_schema_version(),
            defaults: Map::new(),
            migrations: Vec::new(),
        }
    }
}

fn default_schema_version() -> u32 {
    1
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginEntry {
    #[serde(default)]
    pub worker: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginManifest {
    pub manifest_version: u32,
    pub id: String,
    pub name: String,
    pub version: String,
    #[serde(default)]
    pub publisher: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub license: String,
    pub sdk: SdkRange,
    pub targets: Vec<String>,
    #[serde(default)]
    pub entry: Option<PluginEntry>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub assets: Option<ThemeAssets>,
    #[serde(
        default,
        deserialize_with = "theme_engine::deserialize_present",
        skip_serializing_if = "Option::is_none"
    )]
    pub theme_engine: Option<Value>,
    pub contributes: Vec<Contribution>,
    #[serde(default)]
    pub permissions: Vec<String>,
    #[serde(default)]
    pub optional_permissions: Vec<String>,
    #[serde(default)]
    pub config: ConfigSpec,
}

pub struct ValidatedPackage {
    pub manifest: PluginManifest,
    pub asset_hashes: BTreeMap<String, String>,
    pub sha256: String,
    pub files: BTreeMap<String, Vec<u8>>,
}

pub fn slot_required_permission(slot: &str) -> Option<&'static str> {
    match slot {
        "client.interface" | "client.navigation" | "client.home" | "client.playlist" | "client.album"
        | "client.search" | "client.library" | "client.settings" => Some("ui.layout.replace"),
        "player.page" | "player.bar" | "player.cover" | "player.lyrics" | "player.progress"
        | "player.queue" => Some("ui.player.replace"),
        "player.background" | "player.actions" | "player.progress.markers" | "theme.tokens" => {
            Some("ui.contribute")
        }
        "policy.next" => Some("policy.next"),
        _ => None,
    }
}

pub fn valid_plugin_id(id: &str) -> bool {
    if id.len() < 3 || id.len() > 80 || id.starts_with("builtin.") {
        return false;
    }
    let parts: Vec<&str> = id.split('.').collect();
    if !(2..=6).contains(&parts.len()) {
        return false;
    }
    parts.iter().all(|seg| {
        !seg.is_empty()
            && seg.as_bytes()[0].is_ascii_lowercase()
            && seg
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
            && !seg.ends_with('-')
    })
}

fn safe_color_value(raw: &str) -> bool {
    let s = raw.trim();
    if s.len() > 64 || s.contains([';', '{', '}', '(', ')']) && !s.starts_with("rgb") && !s.starts_with("hsl") {
        return false;
    }
    if let Some(hex_body) = s.strip_prefix('#') {
        return matches!(hex_body.len(), 3 | 4 | 6 | 8)
            && hex_body.bytes().all(|b| b.is_ascii_hexdigit());
    }
    let fn_ok = (s.starts_with("rgb(")
        || s.starts_with("rgba(")
        || s.starts_with("hsl(")
        || s.starts_with("hsla("))
        && s.ends_with(')');
    if !fn_ok {
        return false;
    }
    let inner = &s[s.find('(').unwrap() + 1..s.len() - 1];
    !inner.is_empty()
        && inner.bytes().all(|b| {
            b.is_ascii_digit() || matches!(b, b',' | b' ' | b'.' | b'%' | b'/' | b'-')
        })
}

fn safe_length_value(raw: &str) -> bool {
    let s = raw.trim();
    let Some(unit_idx) = s.find(|c: char| !(c.is_ascii_digit() || c == '.')) else {
        return s == "0";
    };
    let (num_str, unit) = s.split_at(unit_idx);
    if num_str.starts_with('.') || num_str.ends_with('.') {
        return false;
    }
    let Ok(val) = num_str.parse::<f64>() else {
        return false;
    };
    val.is_finite()
        && (0.0..=200.0).contains(&val)
        && matches!(unit, "px" | "rem" | "em" | "%")
}

fn safe_number_value(raw: &str) -> bool {
    let Ok(val) = raw.trim().parse::<f64>() else {
        return false;
    };
    val.is_finite() && (0.0..=3.0).contains(&val)
}

pub fn validate_theme_tokens(value: &Value) -> Result<BTreeMap<String, String>, String> {
    let obj = value
        .as_object()
        .ok_or("INVALID_MANIFEST: 主题文件必须是 JSON 对象")?;
    let contract = theme_contract();
    let tokens = &contract["themeTokens"];
    if obj.len() > contract["limits"]["maxTokens"].as_u64().unwrap() as usize {
        return Err("INVALID_MANIFEST: 主题变量数量超出上限".into());
    }
    let mut out = BTreeMap::new();
    for (k, v) in obj {
        let val = v
            .as_str()
            .ok_or_else(|| format!("INVALID_MANIFEST: 主题变量 {k} 必须为字符串"))?
            .trim();
        let key = k.strip_prefix("dark.").unwrap_or(k);
        let valid = if contains_string(&tokens["color"], key) {
            safe_color_value(val)
        } else if contains_string(&tokens["length"], key) {
            safe_length_value(val)
        } else if contains_string(&tokens["number"], key) {
            safe_number_value(val)
        } else {
            valid_client_style(key, val)
        };
        if !valid {
            return Err(format!("INVALID_MANIFEST: 非法的主题变量值 ({k}: {val})"));
        }
        out.insert(k.clone(), val.to_owned());
    }
    Ok(out)
}

fn action_permission(action: &str) -> Option<Option<&'static str>> {
    match action {
        "playback.toggle"
        | "playback.play"
        | "playback.pause"
        | "playback.next"
        | "playback.previous"
        | "playback.like"
        | "playback.cycleRepeat"
        | "playback.toggleShuffle" => Some(Some("playback.control")),
        "ui.closePlayer" | "ui.openPlayer" | "ui.toggleQueue" | "ui.restoreDefault"
        | "ui.toggleFocus" => Some(None),
        "lyrics.toggleSubline" => Some(Some("lyrics.read")),
        _ => None,
    }
}

fn is_valid_plugin_action(action: &str) -> bool {
    let Some(cmd) = action.strip_prefix("plugin.") else {
        return false;
    };
    (1..=40).contains(&cmd.len())
        && cmd
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

fn validate_client_layout(slot: &str, root: &Value) -> Result<(), String> {
    let regions = theme_contract()["clientRegions"][slot]
        .as_array()
        .ok_or("INVALID_MANIFEST: 未知页面布局")?;
    let mut seen = HashSet::new();
    let mut pending = vec![(root, 1)];
    let mut count = 0;
    while let Some((node, depth)) = pending.pop() {
        count += 1;
        if depth > MAX_TREE_DEPTH || count > MAX_NODES || node.get("action").is_some() {
            return Err("INVALID_MANIFEST: 页面布局超出上限或含有脚本操作".into());
        }
        match node["type"].as_str() {
            Some("Region") => {
                let name = node["name"].as_str().unwrap_or_default();
                if !regions.iter().any(|id| id == name)
                    || node.get("title").is_some_and(|title| {
                        !title.as_str().is_some_and(|s| s.chars().count() <= 80)
                    })
                    || !seen.insert(name)
                    || node.get("children").is_some()
                {
                    return Err("INVALID_MANIFEST: 无效或重复的页面区域".into());
                }
            }
            Some("Row" | "Column" | "Card") => {
                let children = node["children"]
                    .as_array()
                    .filter(|list| !list.is_empty() && list.len() <= MAX_NODES - count)
                    .ok_or("INVALID_MANIFEST: 无效的页面容器")?;
                pending.extend(children.iter().map(|child| (child, depth + 1)));
            }
            _ => return Err("INVALID_MANIFEST: 未知页面组件".into()),
        }
    }
    if slot == "client.navigation"
        && !["home", "explore", "library", "settings"].iter().all(|id| seen.contains(*id))
    {
        return Err("INVALID_MANIFEST: 导航缺少必要入口".into());
    }
    Ok(())
}

fn validate_view_node(
    manifest: &PluginManifest,
    node: &Value,
    depth: usize,
    count: &mut usize,
) -> Result<(), String> {
    if depth > MAX_TREE_DEPTH {
        return Err("INVALID_MANIFEST: 声明式布局嵌套层级超出上限".into());
    }
    *count += 1;
    if *count > MAX_NODES {
        return Err("INVALID_MANIFEST: 声明式布局节点数超出上限".into());
    }
    let obj = node
        .as_object()
        .ok_or("INVALID_MANIFEST: 声明式布局节点必须为对象")?;
    let node_type = obj
        .get("type")
        .and_then(Value::as_str)
        .ok_or("INVALID_MANIFEST: 声明式布局节点缺少 type")?;
    if !contains_string(&theme_contract()["nodeTypes"], node_type) {
        return Err(format!("INVALID_MANIFEST: 未允许的组件类型 ({node_type})"));
    }
    theme_engine::validate_node(manifest, node_type, node)?;
    if node_type == "SlotEmbed" {
        let slot = obj.get("slot").and_then(Value::as_str);
        if !slot.is_some_and(|id| capability_registry()["embeddedSlots"][id].is_object())
            || obj.contains_key("children")
        {
            return Err("INVALID_MANIFEST: 只能嵌入内置播放子槽，且不能包含子节点".into());
        }
    }
    if let Some(action) = obj.get("action").and_then(Value::as_str) {
        if action_permission(action).is_none() && !is_valid_plugin_action(action) {
            return Err(format!("INVALID_MANIFEST: 未允许的操作标识 ({action})"));
        }
    }
    if let Some(children) = obj.get("children") {
        let arr = children
            .as_array()
            .ok_or("INVALID_MANIFEST: children 必须是数组")?;
        for child in arr {
            validate_view_node(manifest, child, depth + 1, count)?;
        }
    }
    Ok(())
}

pub(super) fn validate_view(
    manifest: &PluginManifest,
    slot: &str,
    node: &Value,
) -> Result<(), String> {
    if slot == "client.interface" {
        return super::interface::validate(node, manifest);
    }
    if slot.starts_with("client.") {
        if let Some(surface) = node.get("surface") {
            super::surface::validate(surface, slot, manifest)?;
        }
        validate_client_layout(slot, node)
    } else {
        validate_view_node(manifest, node, 1, &mut 0)
    }
}

pub fn validate_manifest_json(manifest: &PluginManifest) -> Result<(), String> {
    theme_engine::validate_manifest(manifest)?;
    if !valid_plugin_id(&manifest.id) {
        return Err("INVALID_MANIFEST: 插件 ID 须为反向域名格式且不可使用 builtin.*".into());
    }
    if manifest.name.trim().is_empty() || manifest.name.len() > 80 {
        return Err("INVALID_MANIFEST: 插件名称非法".into());
    }
    if Version::parse(&manifest.version).is_err() {
        return Err("INVALID_MANIFEST: 插件版本号须符合 SemVer".into());
    }
    if manifest.targets.is_empty()
        || !manifest
            .targets
            .iter()
            .all(|t| ALLOWED_TARGETS.contains(&t.as_str()))
    {
        return Err("INVALID_MANIFEST: targets 包含未支持的平台".into());
    }
    if manifest.contributes.is_empty() {
        return Err("INVALID_MANIFEST: contributes 不能为空".into());
    }
    for perm in manifest
        .permissions
        .iter()
        .chain(&manifest.optional_permissions)
    {
        if !capability_known("permissions", perm) {
            return Err(format!("INVALID_MANIFEST: 未知权限标识 ({perm})"));
        }
    }
    for permission in &manifest.permissions {
        if !capability_supports_manifest("permissions", permission, manifest, true) {
            return Err(format!(
                "UNSUPPORTED_CAPABILITY: 必需权限 {} 尚未实现",
                permission
            ));
        }
    }
    let required_set: HashSet<&str> = manifest.permissions.iter().map(String::as_str).collect();
    if let Some(worker_path) = manifest.entry.as_ref().and_then(|e| e.worker.as_deref()) {
        let norm = validate_entry_path(worker_path)?;
        if !norm.starts_with("scripts/") || !norm.ends_with(".js") {
            return Err("INVALID_MANIFEST: entry.worker 必须位于 scripts/*.js".into());
        }
    }
    let has_worker = manifest
        .entry
        .as_ref()
        .and_then(|e| e.worker.as_deref())
        .is_some();
    for contrib in &manifest.contributes {
        if contrib.slot == "client.interface"
            && (manifest.manifest_version != 3 || contrib.platform.as_deref() != Some("desktop"))
        {
            return Err("INVALID_MANIFEST: client.interface 仅支持清单 v3 和 desktop".into());
        }
        let Some(req_perm) = slot_required_permission(&contrib.slot) else {
            return Err(format!("INVALID_MANIFEST: 未允许的槽位 ({})", contrib.slot));
        };
        if !capability_implemented("slots", &contrib.slot) {
            return Err(format!(
                "UNSUPPORTED_CAPABILITY: 槽位 {} 尚无宿主挂点",
                contrib.slot
            ));
        }
        if !required_set.contains(req_perm) {
            return Err(format!(
                "PLUGIN_DENIED: 槽位 {} 缺少必需权限 {}",
                contrib.slot, req_perm
            ));
        }
        if !matches_target(&manifest.targets, contrib) {
            return Err(format!("INVALID_MANIFEST: 槽位 {} 与目标平台不匹配", contrib.slot));
        }
        if contrib.slot == "theme.tokens" {
            if contrib.tokens.is_none() {
                return Err("INVALID_MANIFEST: theme.tokens 缺少 tokens 文件路径".into());
            }
            if let Some(scope) = &contrib.scope {
                if scope != "global" && slot_required_permission(scope) != Some("ui.player.replace") {
                    return Err(format!("INVALID_MANIFEST: 无效的主题作用域 ({scope})"));
                }
            }
        } else if contrib.slot == "policy.next" {
            if !has_worker {
                return Err("INVALID_MANIFEST: policy.next 槽位必须声明 entry.worker 脚本入口".into());
            }
        } else if contrib.view.is_none() {
            return Err(format!(
                "INVALID_MANIFEST: 槽位 {} 缺少 view 布局文件",
                contrib.slot
            ));
        }
    }
    if let Some(assets) = &manifest.assets {
        if !manifest.contributes.iter().any(|c| {
            c.slot == "theme.tokens" && c.scope.as_deref().unwrap_or("global") == "global"
        }) {
            return Err("INVALID_MANIFEST: 主题资源需声明全局主题".into());
        }
        assets.entries()?;
    }
    if manifest.config.schema_version == 0 {
        return Err("INVALID_MANIFEST: config.schemaVersion 必须 >= 1".into());
    }
    Ok(())
}

pub fn validate_archive(archive: ArchiveContents) -> Result<ValidatedPackage, String> {
    let manifest_bytes = archive
        .files
        .get("manifest.json")
        .ok_or("INVALID_MANIFEST: 压缩包根目录缺少 manifest.json")?;
    let manifest: PluginManifest = serde_json::from_slice(manifest_bytes)
        .map_err(|e| format!("INVALID_MANIFEST: manifest.json 解析失败 ({e})"))?;
    validate_manifest_json(&manifest)?;
    let asset_hashes = match &manifest.assets {
        Some(assets) => assets.validate_files(&archive.files)?,
        None => BTreeMap::new(),
    };

    for contrib in &manifest.contributes {
        if let Some(view_path) = &contrib.view {
            let norm = validate_entry_path(view_path)?;
            let raw = archive
                .files
                .get(&norm)
                .ok_or_else(|| format!("INVALID_MANIFEST: 缺少声明的视图文件 ({norm})"))?;
            let parsed: Value = serde_json::from_slice(raw)
                .map_err(|e| format!("INVALID_MANIFEST: 视图 JSON 无效 ({norm}: {e})"))?;
            validate_view(&manifest, &contrib.slot, &parsed)?;
        }
        if let Some(token_path) = &contrib.tokens {
            let norm = validate_entry_path(token_path)?;
            let raw = archive
                .files
                .get(&norm)
                .ok_or_else(|| format!("INVALID_MANIFEST: 缺少声明的主题文件 ({norm})"))?;
            let parsed: Value = serde_json::from_slice(raw)
                .map_err(|e| format!("INVALID_MANIFEST: 主题 JSON 无效 ({norm}: {e})"))?;
            let tokens = validate_theme_tokens(&parsed)?;
            if contrib.scope.as_deref().unwrap_or("global") != "global"
                && tokens.keys().any(|key| !key.starts_with("--"))
            {
                return Err("INVALID_MANIFEST: 整体外观规则仅适用于全局主题".into());
            }
        }
    }

    if let Some(worker_path) = manifest.entry.as_ref().and_then(|e| e.worker.as_deref()) {
        let norm = validate_entry_path(worker_path)?;
        let raw = archive
            .files
            .get(&norm)
            .ok_or_else(|| format!("INVALID_MANIFEST: 缺少声明的脚本入口 ({norm})"))?;
        if raw.len() > MAX_SCRIPT_BYTES {
            return Err(format!("INVALID_MANIFEST: 脚本入口体积超出上限 ({norm})"));
        }
        std::str::from_utf8(raw)
            .map_err(|_| format!("INVALID_MANIFEST: 脚本入口必须为合法 UTF-8 ({norm})"))?;
    }

    Ok(ValidatedPackage {
        manifest,
        asset_hashes,
        sha256: archive.sha256,
        files: archive.files,
    })
}

/// 在配置副本上按 schemaVersion 顺序执行迁移；失败时返回错误且不污染原配置。
pub fn migrate_config_copy(
    old_version: u32,
    old_values: &Map<String, Value>,
    target: &ConfigSpec,
) -> Result<(u32, Map<String, Value>), String> {
    let mut version = old_version.max(1);
    let mut current = old_values.clone();
    if version > target.schema_version {
        return Err("MIGRATION_FAILED: 现有插件配置版本高于目标包支持版本".into());
    }
    while version < target.schema_version {
        let Some(step) = target
            .migrations
            .iter()
            .find(|s| s.from == version && s.to > version && s.to <= target.schema_version)
        else {
            return Err(format!(
                "MIGRATION_FAILED: 缺少从配置版本 {version} 升级到 {} 的迁移步骤",
                target.schema_version
            ));
        };
        for req in &step.require_keys {
            if !current.contains_key(req) {
                return Err(format!(
                    "MIGRATION_FAILED: 配置迁移缺少必需字段 ({req})"
                ));
            }
        }
        for (old_k, new_k) in &step.rename {
            if let Some(val) = current.remove(old_k) {
                current.insert(new_k.clone(), val);
            }
        }
        for (k, v) in &step.defaults {
            current.entry(k.clone()).or_insert_with(|| v.clone());
        }
        version = step.to;
    }
    for (k, v) in &target.defaults {
        current.entry(k.clone()).or_insert_with(|| v.clone());
    }
    Ok((target.schema_version, current))
}
