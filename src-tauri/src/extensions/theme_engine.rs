//! 与 Web 端共用声明式主题引擎参数表。参数仅能选择宿主预设，不接受脚本、CSS 或滤镜代码。

use super::manifest::{PluginManifest, HOST_SDK_VERSION};
use serde::{Deserialize, Deserializer};
use serde_json::Value;
use std::sync::OnceLock;

// 区分缺省字段和显式 null，避免旧清单绕过版本检查。
pub(super) fn deserialize_present<'de, D: Deserializer<'de>>(
    input: D,
) -> Result<Option<Value>, D::Error> {
    Value::deserialize(input).map(Some)
}

fn schema() -> &'static Value {
    static SCHEMA: OnceLock<Value> = OnceLock::new();
    SCHEMA.get_or_init(|| {
        serde_json::from_str(include_str!("../../../contracts/plugins/theme.v2.json"))
            .expect("主题引擎参数表必须是合法 JSON")
    })
}

fn valid_setting(rule: &Value, value: &Value) -> bool {
    match rule {
        Value::Object(fields) => value.as_object().is_some_and(|settings| {
            settings.iter().all(|(key, item)| {
                fields
                    .get(key)
                    .is_some_and(|nested| valid_setting(nested, item))
            })
        }),
        Value::String(kind) => kind == "boolean" && value.is_boolean(),
        Value::Array(items) if items.first().is_some_and(Value::is_number) => {
            let (Some(min), Some(max), Some(n)) =
                (rule[0].as_f64(), rule[1].as_f64(), value.as_f64())
            else {
                return false;
            };
            (min..=max).contains(&n) && (rule[2] == "float" || n.fract() == 0.0)
        }
        Value::Array(items) => value.is_string() && items.contains(value),
        _ => false,
    }
}

fn declares(manifest: &PluginManifest, id: &str) -> bool {
    manifest
        .permissions
        .iter()
        .chain(&manifest.optional_permissions)
        .any(|p| p == id)
}

pub(super) fn validate_manifest(manifest: &PluginManifest) -> Result<(), String> {
    let version = manifest.manifest_version;
    if !(1..=HOST_SDK_VERSION).contains(&version) {
        return Err("INCOMPATIBLE_VERSION: 不支持的清单版本".into());
    }
    // 按清单版本选择兼容层。v1 包无须放宽原有的 SDK 上限。
    if manifest.sdk.min == 0 || !(manifest.sdk.min..=manifest.sdk.max).contains(&version) {
        return Err(format!(
            "INCOMPATIBLE_VERSION: 清单 v{version} 需兼容 SDK {version}"
        ));
    }
    if version == 1 {
        return if manifest.theme_engine.is_some() {
            Err("INCOMPATIBLE_VERSION: themeEngine 需要 v2 或更高版本清单".into())
        } else {
            Ok(())
        };
    }
    let engine = manifest
        .theme_engine
        .as_ref()
        .filter(|v| valid_setting(schema(), v))
        .ok_or("INVALID_MANIFEST: themeEngine 缺失或含非法参数")?;
    if !manifest
        .contributes
        .iter()
        .any(|c| c.slot == "theme.tokens" && c.scope.as_deref().unwrap_or("global") == "global")
    {
        return Err("INVALID_MANIFEST: 主题需声明全局 theme.tokens".into());
    }
    let required = |id: &str| manifest.permissions.iter().any(|p| p == id);
    if engine.get("layout").is_some() && !required("ui.layout.replace") {
        return Err("INVALID_MANIFEST: 主题布局需要 ui.layout.replace".into());
    }
    if (engine["ambient"]["enabled"] == true || declares(manifest, "visualization.read"))
        && !required("playback.read")
    {
        return Err("INVALID_MANIFEST: 封面氛围或频谱需要 playback.read".into());
    }
    Ok(())
}

pub(super) fn validate_node(
    manifest: &PluginManifest,
    kind: &str,
    node: &Value,
) -> Result<(), String> {
    if kind == "Glass" && manifest.manifest_version < 2 {
        return Err("INVALID_MANIFEST: Glass 仅允许用于 v2 视图".into());
    }
    if kind == "Visualizer" && node.get("source").is_some() {
        match node["source"].as_str() {
            Some("progress") => {}
            Some("spectrum")
                if manifest.manifest_version >= 2 && declares(manifest, "visualization.read") => {}
            Some("spectrum") => {
                return Err("INVALID_MANIFEST: 频谱节点需要 v2 和 visualization.read".into())
            }
            _ => return Err("INVALID_MANIFEST: 不支持的可视化来源".into()),
        }
    }
    Ok(())
}
