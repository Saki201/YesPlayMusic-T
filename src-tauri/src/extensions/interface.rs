//! 桌面模板与渲染端共享节点约束和默认控件清单。外部包只能组合已公开的控件。
use super::{manifest::PluginManifest, surface};
use regex::Regex;
use serde_json::Value;
use std::{
    collections::{HashMap, HashSet},
    sync::LazyLock,
};

static SPEC: LazyLock<Value> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../../../contracts/plugins/interface.v3.json")).unwrap()
});
static PATTERNS: LazyLock<HashMap<String, Regex>> = LazyLock::new(|| {
    SPEC["patterns"]
        .as_object()
        .unwrap()
        .iter()
        .map(|(k, v)| (k.clone(), Regex::new(v.as_str().unwrap()).unwrap()))
        .collect()
});
pub(super) const SOURCES: &[&str] = &[
    include_str!("../../../src/extensions/interface/pages.json"),
    include_str!("../../../src/extensions/interface/chrome.json"),
    include_str!("../../../src/extensions/interface/player.json"),
    include_str!("../../../src/extensions/interface/lists.json"),
    include_str!("../../../src/extensions/interface/shell.json"),
];

fn collect_parts(nodes: &Value, parts: &mut HashSet<String>) {
    for node in nodes.as_array().unwrap() {
        if node["type"] == "Part" {
            assert!(parts.insert(node["name"].as_str().unwrap().to_owned()));
        }
        if let Some(children) = node.get("children") {
            collect_parts(children, parts);
        }
    }
}

static PARTS: LazyLock<HashMap<String, HashSet<String>>> = LazyLock::new(|| {
    let mut result = HashMap::new();
    for raw in SOURCES {
        let defaults: HashMap<String, Value> = serde_json::from_str(raw).unwrap();
        for (name, nodes) in defaults {
            let mut parts = HashSet::new();
            collect_parts(&nodes, &mut parts);
            assert!(result.insert(name, parts).is_none());
        }
    }
    result
});

fn valid_osd(osd: &Value) -> bool {
    osd.as_object().is_some_and(|fields| {
        fields.iter().all(|(k, v)| {
            let number = |lo, hi| v.as_u64().is_some_and(|n| (lo..=hi).contains(&n));
            let choice = |choices: &[&str]| v.as_str().is_some_and(|s| choices.contains(&s));
            match k.as_str() {
                "gap" => number(0, 20),
                "sizePercent" => number(60, 150),
                "subSizePercent" => number(35, 100),
                "weight" | "subWeight" => number(100, 900),
                "subOpacity" => number(20, 100),
                "durationMs" => number(0, 900),
                "angle" => number(0, 360),
                "order" => choice(&["primary-first", "secondary-first"]),
                "align" => choice(&["user", "left", "center", "right"]),
                "layout" => choice(&["user", "single", "double"]),
                "font" => choice(&["user", "system", "serif", "mono", "sans", "rounded"]),
                "motion" => choice(&["none", "fade", "rise", "zoom"]),
                "curve" => choice(&["linear", "ease", "ease-in", "ease-out", "ease-in-out"]),
                "start" | "end" | "base" | "preview" => {
                    v == "user" || v.as_str().is_some_and(|s| PATTERNS["color"].is_match(s))
                }
                _ => false,
            }
        })
    })
}

fn valid_field(value: &Value, rule: &Value) -> bool {
    match rule {
        Value::Array(options) if options[0] == "frame" => value.as_array().is_some_and(|frames| {
            (options[1].as_u64().unwrap()..=options[2].as_u64().unwrap())
                .contains(&(frames.len() as u64))
                && frames.iter().all(|frame| {
                    frame.as_object().is_some_and(|obj| {
                        obj.iter().all(|(key, v)| {
                            let Some(range) = SPEC["types"]["frame"].get(key) else {
                                return false;
                            };
                            v.as_i64().is_some_and(|n| {
                                (range[0].as_i64().unwrap()..=range[1].as_i64().unwrap())
                                    .contains(&n)
                            })
                        })
                    })
                })
        }),
        Value::Array(options) if options[0] == "node" => value.as_array().is_some_and(|items| {
            (rule[1].as_u64().unwrap()..=rule[2].as_u64().unwrap()).contains(&(items.len() as u64))
        }),
        Value::Array(options) => options.contains(value),
        Value::Number(max) => value.as_u64().is_some_and(|n| n <= max.as_u64().unwrap()),
        Value::String(s) if s == "bool" => value.is_boolean(),
        Value::String(s) => PATTERNS
            .get(s)
            .is_some_and(|re| value.as_str().is_some_and(|v| re.is_match(v))),
        _ => false,
    }
}

struct Template<'a> {
    name: &'a str,
    remaining: HashSet<&'a str>,
    total: &'a mut usize,
}
impl Template<'_> {
    fn protected(&self, part: &str) -> bool {
        SPEC["protectedPrefixes"]
            .as_array()
            .unwrap()
            .iter()
            .any(|p| self.name.starts_with(p.as_str().unwrap()))
            || SPEC["protected"][self.name]
                .as_array()
                .is_some_and(|items| items.iter().any(|v| v == part))
    }

    fn visit(
        &mut self,
        node: &Value,
        depth: usize,
        dynamic: bool,
        in_each: bool,
    ) -> Result<(), String> {
        *self.total += 1;
        if depth > SPEC["limits"]["maxDepth"].as_u64().unwrap() as usize
            || *self.total > SPEC["limits"]["maxNodes"].as_u64().unwrap() as usize
        {
            return Err("INVALID_MANIFEST: 模板节点数量或深度越界".into());
        }
        let fields = SPEC["types"]["node"].as_object().unwrap();
        let object = node
            .as_object()
            .ok_or("INVALID_MANIFEST: 模板节点应为对象")?;
        let kind = node["type"]
            .as_str()
            .ok_or("INVALID_MANIFEST: 模板节点缺少类型")?;
        for (key, value) in object {
            let schema = if key == "type" {
                fields.get("type!")
            } else {
                fields.get(key)
            };
            if key.ends_with('!') || !schema.is_some_and(|rule| valid_field(value, rule)) {
                return Err(format!(
                    "INVALID_MANIFEST: 模板 {} 字段 {key} 不合法",
                    self.name
                ));
            }
        }
        if object.contains_key("frames")
            && (object.contains_key("motion") || matches!(kind, "Part" | "Omit" | "When" | "Each"))
        {
            return Err("INVALID_MANIFEST: 动画只能绑定在独立节点上".into());
        }
        if object.contains_key("index")
            && !(self.name == "menu.content" && kind == "Part" && node["name"] == "items")
        {
            return Err("INVALID_MANIFEST: 仅菜单项可声明 index".into());
        }
        if matches!(kind, "Part" | "Omit") {
            let part = node["name"]
                .as_str()
                .ok_or("INVALID_MANIFEST: 模板控件缺少名称")?;
            if dynamic || !self.remaining.remove(part) || (kind == "Omit" && self.protected(part)) {
                return Err(format!(
                    "INVALID_MANIFEST: 模板 {} 不允许此控件声明 {part}",
                    self.name
                ));
            }
        }
        if (kind == "Each" && in_each)
            || (kind == "Button"
                && (self.name.starts_with("button.") || self.name.starts_with("slider.")))
        {
            return Err("INVALID_MANIFEST: 禁止循环嵌套或交互控件嵌套".into());
        }
        let conditional = matches!(kind, "Each" | "When");
        if conditional && !object.contains_key("bind") {
            return Err("INVALID_MANIFEST: 条件或循环缺少绑定".into());
        }
        if kind == "Button" && !object.contains_key("action") && !object.contains_key("toggle") {
            return Err("INVALID_MANIFEST: 按钮缺少动作".into());
        }
        let container = conditional || matches!(kind, "Box" | "Row" | "Column" | "Glass");
        if container != object.contains_key("children") {
            return Err("INVALID_MANIFEST: 节点与子项不匹配".into());
        }
        if let Some(children) = node["children"].as_array() {
            for child in children {
                self.visit(
                    child,
                    depth + 1,
                    dynamic || conditional,
                    in_each || kind == "Each",
                )?;
            }
        }
        Ok(())
    }
}

pub(super) fn validate(view: &Value, manifest: &PluginManifest) -> Result<(), String> {
    let required = |id: &str| manifest.permissions.iter().any(|p| p == id);
    if manifest.manifest_version != 3 || !required("ui.layout.replace") {
        return Err("INVALID_MANIFEST: 桌面模板需要清单 v3 与布局权限".into());
    }
    if view["type"] != "Interface"
        || !view.as_object().is_some_and(|obj| {
            obj.keys()
                .all(|k| matches!(k.as_str(), "type" | "templates" | "rules" | "osd"))
        })
    {
        return Err("INVALID_MANIFEST: 桌面模板根节点不合法".into());
    }
    if view.get("osd").is_some_and(|osd| !valid_osd(osd))
        || view
            .get("rules")
            .is_some_and(|rules| !surface::valid_rules(rules))
    {
        return Err("INVALID_MANIFEST: 桌面歌词或样式不合法".into());
    }
    let templates = view["templates"]
        .as_object()
        .ok_or("INVALID_MANIFEST: 缺少模板集合")?;
    if templates.len() > SPEC["limits"]["maxTemplates"].as_u64().unwrap() as usize {
        return Err("INVALID_MANIFEST: 模板数量超限".into());
    }
    let mut total = 0;
    for (name, root) in templates {
        if ["player.", "lyrics.", "queue."]
            .iter()
            .any(|prefix| name.starts_with(prefix))
            && !required("ui.player.replace")
        {
            return Err("PLUGIN_DENIED: 播放模板需要 ui.player.replace".into());
        }
        let parts = PARTS
            .get(name)
            .ok_or_else(|| format!("INVALID_MANIFEST: 未知模板 {name}"))?;
        let nodes = root
            .as_array()
            .filter(|items| (1..=96).contains(&items.len()))
            .ok_or("INVALID_MANIFEST: 模板根节点数量非法")?;
        let mut template = Template {
            name,
            remaining: parts.iter().map(String::as_str).collect(),
            total: &mut total,
        };
        for node in nodes {
            template.visit(node, 1, false, false)?;
        }
        if !template.remaining.is_empty() {
            return Err(format!("INVALID_MANIFEST: 模板 {name} 缺少控件"));
        }
    }
    Ok(())
}
