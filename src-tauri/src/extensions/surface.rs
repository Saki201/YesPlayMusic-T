//! 桌面主题布局与样式在写入插件目录之前校验，渲染端复用同一份协议。
use super::manifest::PluginManifest;
use regex::Regex;
use serde_json::Value;
use std::{collections::HashMap, sync::LazyLock};

static SPEC: LazyLock<Value> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../../../contracts/plugins/surface.v3.json")).unwrap()
});
static PATTERNS: LazyLock<HashMap<String, Regex>> = LazyLock::new(|| {
    SPEC["patterns"]
        .as_object()
        .unwrap()
        .iter()
        .map(|(k, v)| (k.clone(), Regex::new(v.as_str().unwrap()).unwrap()))
        .collect()
});

fn listed(name: &str, s: &str) -> bool {
    SPEC[name].as_array().unwrap().iter().any(|v| v == s)
}
fn valid_style(text: &str) -> bool {
    !text.contains("/*")
        && !text.contains("*/")
        && PATTERNS["func"]
            .captures_iter(text)
            .all(|m| listed("functions", &m[1]))
        && text.split(';').all(|d| {
            let Some((key, v)) = d.split_once(':') else {
                return false;
            };
            !v.trim().is_empty()
                && !v.contains(':')
                && (listed("properties", key) || PATTERNS["property"].is_match(key))
                && (key != "content" || v == r#""""#)
        })
}

fn accepts(v: &Value, r: &Value) -> bool {
    if let Some(options) = r.as_array() {
        if let Some(min) = r[1].as_u64() {
            return v.as_array().is_some_and(|a| {
                (min..=r[2].as_u64().unwrap()).contains(&(a.len() as u64))
                    && a.iter().all(|item| accepts(item, &r[0]))
            });
        }
        return options.contains(v);
    }
    if let Some(max) = r.as_u64() {
        return v.as_u64().is_some_and(|n| n <= max);
    }
    let Some(name) = r.as_str() else { return false };
    if name == "bool" {
        return v.is_boolean();
    }
    if name == "action" {
        return v.as_str().is_some_and(|s| listed("actions", s));
    }
    if let Some(pattern) = PATTERNS.get(name) {
        return v
            .as_str()
            .is_some_and(|s| pattern.is_match(s) && (name != "style" || valid_style(s)));
    }
    let (Some(fields), Some(obj)) = (SPEC["types"][name].as_object(), v.as_object()) else {
        return false;
    };
    fields
        .keys()
        .filter_map(|k| k.strip_suffix('!'))
        .all(|k| obj.contains_key(k))
        && obj.iter().all(|(k, value)| {
            !k.ends_with('!')
                && fields
                    .get(k)
                    .or_else(|| fields.get(&format!("{k}!")))
                    .is_some_and(|rule| accepts(value, rule))
        })
}

pub(super) fn valid_rules(rules: &Value) -> bool {
    accepts(rules, &SPEC["types"]["surface"]["rules!"])
}

pub(super) fn validate(
    surface: &Value,
    slot: &str,
    manifest: &PluginManifest,
) -> Result<(), String> {
    let required = |name: &str| manifest.permissions.iter().any(|p| p == name);
    if slot != "client.navigation"
        || manifest.manifest_version != 3
        || !required("ui.layout.replace")
        || !accepts(surface, &Value::from("surface"))
    {
        return Err("INVALID_MANIFEST: 桌面主题布局或样式不合法".into());
    }
    let mut ids = std::collections::HashSet::new();
    if !surface["groups"]
        .as_array()
        .unwrap()
        .iter()
        .all(|group| ids.insert(group["id"].as_str().unwrap()))
    {
        return Err("INVALID_MANIFEST: 导航分组 ID 重复".into());
    }
    let has = |name: &str| {
        surface["groups"].as_array().unwrap().iter().any(|group| {
            group["items"]
                .as_array()
                .unwrap()
                .iter()
                .any(|item| item["action"] == name)
        })
    };
    if !has("home")
        || !(surface.get("preferences").is_some() || has("settings") || has("preferences"))
        || (has("fm") && !required("playback.control"))
    {
        return Err("INVALID_MANIFEST: 缺少主页、设置入口或播放权限".into());
    }
    Ok(())
}
