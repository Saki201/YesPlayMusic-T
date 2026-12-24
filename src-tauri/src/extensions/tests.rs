use super::*;
use crate::extensions::archive::build_test_zip;
use crate::extensions::coordinator::{RuntimeCoordinator, RuntimeUpdate};
use crate::extensions::manifest::{Contribution, PluginManifest};
use crate::extensions::runtime::PluginRuntimeManager;
use serde_json::json;

fn temp_root() -> PathBuf {
    std::env::temp_dir().join(format!("ypm-ext-{:016x}", rand::random::<u64>()))
}

fn sample_view() -> Vec<u8> {
    serde_json::to_vec(&json!({
        "type": "Column",
        "gap": "16px",
        "children": [
            { "type": "Cover", "radius": "24px" },
            { "type": "TrackInfo" },
            { "type": "ProgressBar" },
            { "type": "PlaybackControls" },
            { "type": "ActionButton", "label": "关闭", "action": "ui.closePlayer" }
        ]
    }))
    .unwrap()
}

fn sample_theme() -> Vec<u8> {
    serde_json::to_vec(&json!({
        "--ypm-plugin-accent": "#2563eb",
        "--ypm-plugin-radius": "20px",
        "--ypm-plugin-font-scale": "1.05"
    }))
    .unwrap()
}

fn sample_zip(manifest_val: Value) -> Vec<u8> {
    sample_zip_with_view(manifest_val, &sample_view())
}

fn sample_zip_with_view(manifest_val: Value, view: &[u8]) -> Vec<u8> {
    let m = serde_json::to_vec(&manifest_val).unwrap();
    let t = sample_theme();
    build_test_zip(&[
        ("manifest.json", &m, 8, 0),
        ("views/player.json", view, 8, 0),
        ("themes/studio.json", &t, 0, 0),
    ])
}

fn v1_manifest() -> Value {
    json!({
        "manifestVersion": 1,
        "id": "org.example.studio",
        "name": "Studio Player",
        "version": "1.0.0",
        "publisher": "Example",
        "description": "Declarative test player",
        "license": "MIT",
        "sdk": { "min": 1, "max": 1 },
        "targets": ["windows", "android", "web"],
        "contributes": [
            { "slot": "player.page", "platform": "desktop", "view": "views/player.json" },
            { "slot": "theme.tokens", "scope": "player.page", "tokens": "themes/studio.json" }
        ],
        "permissions": ["ui.player.replace", "ui.contribute", "playback.read", "playback.control"],
        "optionalPermissions": ["storage.own"],
        "config": {
            "schemaVersion": 1,
            "defaults": { "density": "compact" }
        }
    })
}

fn v2_manifest() -> Value {
    let mut value = v1_manifest();
    value["manifestVersion"] = json!(2);
    value["sdk"] = json!({"min": 2, "max": 2});
    value["contributes"][1]["scope"] = json!("global");
    value["themeEngine"] = json!({
        "material": {"quality": "high", "blur": 32, "strength": 0.055, "dispersion": 0.012},
        "motion": {"spring": {"stiffness": 180, "damping": 22}, "lyricAnchor": 0.46},
        "ambient": {"enabled": true, "durationMs": 350}
    });
    value["optionalPermissions"] = json!(["visualization.read"]);
    value
}

#[test]
fn desktop_surface_respects_sdk_permissions_and_style_scope() {
    let mut manifest: PluginManifest = serde_json::from_value(v2_manifest()).unwrap();
    let mut view = json!({
        "type": "Column",
        "children": (["home", "explore", "library", "settings"].map(|name|json!({"type":"Region","name":name}))),
        "surface": {
            "groups":[{"id":"links","items":[{"action":"home","label":"主页"},{"action":"settings","label":"设置"}]}],
            "rules":[{"selector":"& .track","style":"color:#aabbcc"}]
        }
    });
    manifest.permissions.push("ui.layout.replace".into());
    let check =
        |m: &PluginManifest, v: &Value| super::manifest::validate_view(m, "client.navigation", v);
    assert!(check(&manifest, &view).is_err());
    manifest.manifest_version = 3;
    check(&manifest, &view).unwrap();
    view["surface"]["rules"][0]["style"] = json!("background:url(https://example.org)");
    assert!(check(&manifest, &view).is_err());
}

#[test]
#[ignore = "需用 YPM_TEST_THEME 指定外部桌面整包"]
fn external_desktop_theme_round_trip() {
    let file = std::env::var_os("YPM_TEST_THEME").unwrap();
    let root = temp_root();
    let store = ExtensionStore::open(root.clone());
    let bytes = fs::read(file).unwrap();
    let manifest = validate_archive(unpack_zip(&bytes).unwrap())
        .unwrap()
        .manifest;
    store
        .install_bytes(&bytes, "guest", &manifest.permissions, "local")
        .unwrap();
    let state = store.apply_theme("desktop", &manifest.id, "guest").unwrap();
    assert_eq!(state.packages[0].theme_engine, manifest.theme_engine);
    for slot in [
        "theme.tokens",
        "client.navigation",
        "client.home",
        "player.page",
        "player.bar",
    ] {
        assert_eq!(state.selections.desktop.get(slot), Some(&manifest.id));
    }
    assert!(store.apply_theme("mobile", &manifest.id, "guest").is_err());
    drop(store);
    let reopened = ExtensionStore::open(root.clone());
    let snapshot = reopened.get_state("guest").unwrap();
    assert_eq!(
        snapshot.selections.desktop.get("client.navigation"),
        Some(&manifest.id)
    );
    let removed = reopened.uninstall(&manifest.id, "guest", true).unwrap();
    assert!(removed.packages.is_empty());
    assert!(removed.selections.desktop.is_empty());
    let _ = fs::remove_dir_all(root);
}

#[test]
fn lumi_v2_can_be_applied_to_both_platforms_without_spectrum() {
    let root = temp_root();
    let store = ExtensionStore::open(root.clone());
    let bytes = include_bytes!("../../../examples/themes/Lumi-2.ypmplugin");
    let manifest = validate_archive(unpack_zip(bytes).unwrap())
        .unwrap()
        .manifest;
    assert_eq!(manifest.manifest_version, 2);
    store
        .install_bytes(bytes, "guest", &manifest.permissions, "local")
        .unwrap();
    for platform in ["desktop", "mobile"] {
        let state = store.apply_theme(platform, &manifest.id, "guest").unwrap();
        let pkg = &state.packages[0];
        assert!(pkg.enabled);
        assert_eq!(pkg.theme_engine, manifest.theme_engine);
        assert!(!pkg
            .granted_permissions
            .iter()
            .any(|p| p == "visualization.read"));
        let slots = if platform == "desktop" {
            &state.selections.desktop
        } else {
            &state.selections.mobile
        };
        for key in ["theme.tokens", "player.page", "player.bar"] {
            assert_eq!(slots.get(key), Some(&manifest.id));
        }
    }
    let _ = fs::remove_dir_all(root);
}

#[test]
fn theme_v2_hydrates_and_revokes_optional_spectrum_without_disabling_the_player() {
    let root = temp_root();
    let store = ExtensionStore::open(root.clone());
    let plugin = v2_manifest();
    let id = plugin["id"].as_str().unwrap();
    let bytes = sample_zip_with_view(
        plugin.clone(),
        br#"{"type":"Glass","children":[{"type":"Visualizer","source":"spectrum"}]}"#,
    );
    let mut granted = validate_archive(unpack_zip(&bytes).unwrap())
        .unwrap()
        .manifest
        .permissions;
    let spectrum = ["visualization.read".to_owned()];
    granted.extend_from_slice(&spectrum);
    store
        .install_bytes(&bytes, "guest", &granted, "local")
        .unwrap();
    let state = store.apply_theme("desktop", id, "guest").unwrap();
    let pkg = &state.packages[0];
    assert!(pkg.granted_permissions.contains(&spectrum[0]));
    assert_eq!(pkg.views["views/player.json"]["type"], "Glass");
    let hydrated = serde_json::to_value(pkg).unwrap();
    assert_eq!(hydrated["manifestVersion"], 2);
    assert_eq!(hydrated["themeEngine"], plugin["themeEngine"]);
    let revoked = store
        .update_permissions(id, "guest", &[], &spectrum)
        .unwrap();
    assert!(revoked.packages[0].enabled);
    assert!(!revoked.packages[0]
        .granted_permissions
        .contains(&spectrum[0]));
    store.mark_healthy().unwrap();
    drop(store);
    let store = ExtensionStore::open(root.clone());
    let reloaded = store.get_state("guest").unwrap();
    let pkg = &reloaded.packages[0];
    assert!(pkg.enabled && pkg.revoked_permissions.contains(&spectrum[0]));
    assert_eq!(pkg.theme_engine.as_ref(), Some(&plugin["themeEngine"]));
    assert!(!store.get_state("account-9").unwrap().packages[0].enabled);
    let _ = fs::remove_dir_all(root);
}

#[test]
fn theme_v2_rejects_unknown_nested_keys_bad_bounds_and_missing_permissions() {
    let check = |value| {
        let manifest = serde_json::from_value(value).unwrap();
        manifest::validate_manifest_json(&manifest)
    };
    let mut metadata = v2_manifest();
    metadata["contributes"] = json!([metadata["contributes"][1]]);
    metadata["themeEngine"]["layout"] = json!({"barAlign": "center", "barWidth": 720});
    metadata["permissions"] = json!(["ui.contribute", "ui.layout.replace", "playback.read"]);
    metadata["optionalPermissions"] = json!([]);
    // 纯主题也可以使用布局和环境光，不需要额外声明播放视图。
    check(metadata.clone()).unwrap();
    for required in [
        json!(["ui.contribute", "playback.read"]),
        json!(["ui.contribute", "ui.layout.replace"]),
    ] {
        metadata["permissions"] = required;
        assert!(check(metadata.clone()).is_err());
    }
    for invalid in [
        Value::Null,
        json!([]),
        json!({"material":{"shader":"url(#lens)"}}),
        json!({"material":{"blur":1.5}}),
        json!({"material":{"quality":"extreme"}}),
        json!({"material":{"strength":0.13}}),
        json!({"ambient":{"enabled":1}}),
        json!({"ambient":{"opacity":-0.01}}),
        json!({"motion":{"spring":{"constructor":1}}}),
        json!({"motion":{"spring":{"damping":"5"}}}),
        json!({"motion":{"spring":{"stiffness":421}}}),
    ] {
        let mut plugin = v2_manifest();
        plugin["themeEngine"] = invalid;
        assert!(check(plugin).unwrap_err().contains("INVALID_MANIFEST"));
    }
    let mut plugin = v2_manifest();
    plugin["sdk"]["max"] = json!(1);
    assert!(check(plugin).unwrap_err().contains("INCOMPATIBLE_VERSION"));
    let mut missing = v2_manifest();
    missing.as_object_mut().unwrap().remove("themeEngine");
    assert!(check(missing).is_err());
    let mut scoped = v2_manifest();
    scoped["contributes"][1]["scope"] = json!("player.page");
    assert!(check(scoped).is_err());
    let mut old = v1_manifest();
    old["themeEngine"] = Value::Null;
    assert!(check(old).unwrap_err().contains("INCOMPATIBLE_VERSION"));
}

#[test]
fn theme_v2_validates_view_capabilities_recursively() {
    let validate = |manifest, node| {
        let zip = sample_zip_with_view(manifest, &serde_json::to_vec(&node).unwrap());
        validate_archive(unpack_zip(&zip).unwrap())
    };
    let spectrum = json!({"type":"Row","children":[{"type":"Visualizer","source":"spectrum"}]});
    assert!(validate(v1_manifest(), json!({"type":"Glass"})).is_err());
    assert!(validate(v1_manifest(), spectrum.clone()).is_err());
    assert!(validate(
        v1_manifest(),
        json!({"type":"Visualizer","source":"progress"})
    )
    .is_ok());
    assert!(validate(v2_manifest(), json!({"type":"Visualizer","source":"audio"})).is_err());
    let mut plugin = v2_manifest();
    plugin["optionalPermissions"] = json!([]);
    assert!(validate(plugin.clone(), spectrum.clone()).is_err());
    plugin["permissions"] = json!(["ui.player.replace", "ui.contribute", "visualization.read"]);
    plugin["themeEngine"] = json!({});
    assert!(validate(plugin.clone(), spectrum.clone()).is_err());
    plugin["permissions"]
        .as_array_mut()
        .unwrap()
        .push(json!("playback.read"));
    assert!(validate(plugin, spectrum).is_ok());
}

#[test]
fn desktop_layout_can_be_replaced_and_cleared_by_another_theme() {
    let root = temp_root();
    let store = ExtensionStore::open(root.clone());
    let profile = "guest";
    for (bytes, has_layout) in [
        (include_bytes!("../../../examples/themes/Ember.ypmplugin").as_slice(), true),
        (include_bytes!("../../../examples/themes/Pine.ypmplugin").as_slice(), false),
    ] {
        let package = manifest::validate_archive(unpack_zip(bytes).unwrap()).unwrap();
        let id = &package.manifest.id;
        store.install_bytes(bytes, profile, &package.manifest.permissions, "local").unwrap();
        let state = store.apply_theme("desktop", id, profile).unwrap();
        for slot in ["client.navigation", "client.home"] {
            assert_eq!(state.selections.desktop.get(slot), has_layout.then_some(id));
            assert!(!state.selections.mobile.contains_key(slot));
            assert!(store.select_slot("mobile", slot, Some(id), profile).is_err());
        }
    }
    drop(store);
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn cape_theme_installs_pages_and_reads_selected_resources() {
    let root = temp_root();
    let store = ExtensionStore::open(root.clone());
    let bytes = include_bytes!("../../../examples/themes/Cape.ypmplugin");
    let package = manifest::validate_archive(unpack_zip(bytes).unwrap()).unwrap();
    let id = &package.manifest.id;
    store
        .install_bytes(bytes, "guest", &package.manifest.permissions, "local")
        .unwrap();
    let state = store.apply_theme("desktop", id, "guest").unwrap();
    for page in ["playlist", "album", "search", "library", "settings"] {
        let slot = format!("client.{page}");
        assert_eq!(state.selections.desktop.get(&slot), Some(id));
        assert!(!state.selections.mobile.contains_key(&slot));
    }
    let assets = store.read_theme_assets(id, "guest").unwrap();
    assert_eq!(assets.len(), 4);
    assert!(assets["assets/barlow.woff2"].starts_with("d09GMg"));
    assert!(assets["assets/play.png"].starts_with("iVBOR"));
    drop(store);
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn client_theme_package_applies_only_granted_visual_slots() {
    let root = temp_root();
    let store = ExtensionStore::open(root.clone());
    let bytes = include_bytes!("../../../examples/themes/Pine.ypmplugin");
    let package = manifest::validate_archive(unpack_zip(bytes).unwrap()).unwrap();
    assert_eq!(package.manifest.config.schema_version, 1);
    let id = package.manifest.id.as_str();
    let profile = "guest";
    let preset = "builtin.editorial-studio";
    store
        .select_slot("desktop", "player.bar", Some(preset), profile)
        .unwrap();
    store
        .select_slot("mobile", "player.page", Some(preset), profile)
        .unwrap();
    assert!(store
        .select_slot("desktop", "policy.next", Some(preset), profile)
        .is_err());
    assert!(store
        .select_slot("desktop", "player.bar", Some("builtin.spoof"), profile)
        .is_err());
    store
        .install_bytes(bytes, profile, &package.manifest.permissions, "local")
        .unwrap();
    assert!(store.apply_theme("desktop", id, "account-9").is_err());
    assert_eq!(
        store.get_state(profile).unwrap().selections.desktop["player.bar"],
        preset
    );
    let snap = store.apply_theme("desktop", id, profile).unwrap();
    assert!(snap.packages[0].enabled);
    for slot in ["player.page", "player.bar", "theme.tokens"] {
        assert_eq!(snap.selections.desktop[slot], id);
    }
    assert_eq!(snap.selections.mobile["player.page"], preset);
    assert_eq!(
        snap.packages[0].themes["theme.json"]["layout.navigation"],
        "rail"
    );
    store.mark_healthy().unwrap();
    drop(store);
    let store = ExtensionStore::open(root.clone());
    assert_eq!(
        store.get_state(profile).unwrap().selections.desktop["theme.tokens"],
        id
    );
    store.set_safe_mode(true, profile).unwrap();
    assert!(store.apply_theme("mobile", id, profile).is_err());
    let snap = store.restore_defaults(Some("desktop"), profile).unwrap();
    assert!(snap.selections.desktop.is_empty());
    assert_eq!(snap.selections.mobile["player.page"], preset);
    let _ = fs::remove_dir_all(root);
}

#[test]
fn client_theme_rejects_unsupported_values() {
    for value in [
        json!({"dark.layout.navigation": "fixed"}),
        json!({"menu.radius": "49px"}),
        json!({"card.background": "url(https://example.org)"}),
        json!({"card.font": "system;display:none"}),
        json!({"card.position": "fixed"}),
        json!({"osd.start": "#abc"}),
    ] {
        assert!(manifest::validate_theme_tokens(&value).is_err());
    }
}

#[test]
fn embedded_slots_resolve_only_to_builtin_leaves() {
    let validate = |node: Value| {
        let zip = sample_zip_with_view(v1_manifest(), &serde_json::to_vec(&node).unwrap());
        manifest::validate_archive(unpack_zip(&zip).unwrap())
    };
    for slot in [
        "player.cover",
        "player.lyrics",
        "player.progress",
        "player.queue",
    ] {
        assert!(validate(json!({"type": "SlotEmbed", "slot": slot})).is_ok());
    }
    for node in [
        json!({"type": "SlotEmbed"}),
        json!({"type": "SlotEmbed", "slot": "player.page"}),
        json!({"type": "SlotEmbed", "slot": "player.lyrics", "children": [{"type": "Text"}]}),
    ] {
        assert!(matches!(validate(node), Err(error) if error.contains("INVALID_MANIFEST")));
    }
}

#[test]
fn desktop_components_accept_local_themes_and_reject_mobile_selection() {
    let root = temp_root();
    let store = ExtensionStore::open(root.clone());
    for slot in [
        "player.cover",
        "player.lyrics",
        "player.progress",
        "player.queue",
    ] {
        let mut plugin = v1_manifest();
        plugin["contributes"][0]["slot"] = json!(slot);
        plugin["contributes"][1]["scope"] = json!(slot);
        let archive = unpack_zip(&sample_zip(plugin.clone())).unwrap();
        manifest::validate_archive(archive).unwrap();
        plugin["contributes"][0]["platform"] = json!("mobile");
        let manifest = serde_json::from_value(plugin).unwrap();
        let error = manifest::validate_manifest_json(&manifest).unwrap_err();
        assert!(error.contains("目标平台不匹配"));
        let error = store
            .select_slot("mobile", slot, Some("org.example.studio"), "guest")
            .unwrap_err();
        assert!(error.contains("UNSUPPORTED_CAPABILITY"));
    }
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn capability_registry_queries_supported_permissions_and_slots() {
    assert!(manifest::capability_implemented("slots", "player.page"));
    assert!(!manifest::capability_implemented(
        "slots",
        "player.background"
    ));
    assert!(!manifest::capability_implemented(
        "permissions",
        "queue.write"
    ));
    assert_eq!(
        manifest::host_capabilities(false)["slots"]["policy.next"]["status"],
        "unavailable"
    );

    let mut manifest: PluginManifest = serde_json::from_value(v1_manifest()).unwrap();
    manifest.optional_permissions = vec!["visualization.read".into()];
    assert_eq!(
        manifest::unsupported_optional_permissions(&manifest),
        vec!["visualization.read"]
    );
    let mut grant = PermissionGrant {
        publisher: manifest.publisher.clone(),
        granted: ["ui.player.replace", "ui.contribute", "visualization.read"]
            .into_iter()
            .map(str::to_owned)
            .collect(),
        ..PermissionGrant::default()
    };
    grant = effective_grant(&manifest, Some(&grant));
    assert!(!grant.granted.contains("visualization.read"));
}

#[test]
fn unsupported_required_capabilities_are_rejected() {
    let mut unsupported_permission: PluginManifest = serde_json::from_value(v1_manifest()).unwrap();
    unsupported_permission
        .permissions
        .push("queue.write".into());
    let error = manifest::validate_manifest_json(&unsupported_permission).unwrap_err();
    assert!(error.contains("UNSUPPORTED_CAPABILITY"));

    let mut unsupported_slot: PluginManifest = serde_json::from_value(v1_manifest()).unwrap();
    unsupported_slot.contributes[0].slot = "player.background".into();
    let error = manifest::validate_manifest_json(&unsupported_slot).unwrap_err();
    assert!(error.contains("UNSUPPORTED_CAPABILITY"));
}

#[test]
fn legacy_manifest_loads_but_is_disabled_when_capabilities_are_unavailable() {
    let root = temp_root();
    let store = ExtensionStore::open(root.clone());
    let permissions = [
        "ui.player.replace",
        "ui.contribute",
        "playback.read",
        "playback.control",
    ]
    .map(str::to_owned);
    store
        .install_bytes(&sample_zip(v1_manifest()), "guest", &permissions, "local")
        .unwrap();
    store.mutate_registry_for_test(true, |registry| {
        let record = registry.packages.get_mut("org.example.studio").unwrap();
        record.enabled = true;
        record.manifest.contributes.push(Contribution {
            slot: "player.background".into(),
            platform: Some("desktop".into()),
            scope: None,
            view: Some("views/player.json".into()),
            tokens: None,
            label: None,
        });
    });
    drop(store);

    let reloaded = ExtensionStore::open(root.clone());
    let state = reloaded.get_state("guest").unwrap();
    let plugin = state
        .packages
        .iter()
        .find(|package| package.id == "org.example.studio")
        .unwrap();
    assert!(!plugin.runnable);
    assert!(!plugin.enabled);
    assert!(plugin
        .unsupported_capabilities
        .contains(&"slot:player.background".into()));
    assert!(reloaded
        .set_enabled("org.example.studio", true, "guest", None)
        .unwrap_err()
        .contains("UNSUPPORTED_CAPABILITY"));

    reloaded.mutate_registry_for_test(false, |registry| {
        registry
            .packages
            .get_mut("org.example.studio")
            .unwrap()
            .enabled = true;
    });
    let generation = reloaded.snapshot_registry().packages["org.example.studio"].generation;
    assert!(reloaded
        .resolve_worker_launch("guest", "org.example.studio", generation)
        .unwrap_err()
        .contains("UNSUPPORTED_CAPABILITY"));
    let _ = fs::remove_dir_all(root);
}

#[test]
fn rejects_corrupt_traversal_symlink_case_collision_and_unsafe_css() {
    // 损坏包
    assert!(unpack_zip(b"not a zip").is_err());

    // 路径穿越
    let trav = build_test_zip(&[("../evil.json", b"{}", 0, 0)]);
    assert!(unpack_zip(&trav).unwrap_err().contains("INVALID_ARCHIVE"));

    // 符号链接 (S_IFLNK = 0o120000 << 16)
    let symlink = build_test_zip(&[("views/link.json", b"/etc/passwd", 0, 0o120777 << 16)]);
    assert!(unpack_zip(&symlink).unwrap_err().contains("符号链接"));

    // 大小写冲突
    let collide = build_test_zip(&[("Views/a.json", b"{}", 0, 0), ("views/A.json", b"{}", 0, 0)]);
    assert!(unpack_zip(&collide).unwrap_err().contains("大小写冲突"));

    // CRC 错
    let mut corrupt = sample_zip(v1_manifest());
    let len = corrupt.len();
    corrupt[len / 2] ^= 0xff;
    assert!(unpack_zip(&corrupt).is_err());

    // 拒绝 CSS 注入（url / 分号）
    assert!(manifest::validate_theme_tokens(&json!({
        "--color-primary": "red; background: url(https://evil.test/x)"
    }))
    .is_err());

    // 共享契约文件中的所有非法样例在 Rust 侧保持一致错误码
    let contract: Value =
        serde_json::from_str(include_str!("../../../contracts/plugins/v1.json")).unwrap();
    for item in contract["fixtures"]["invalidManifests"].as_array().unwrap() {
        let m: PluginManifest = serde_json::from_value(item["manifest"].clone()).unwrap();
        let err = manifest::validate_manifest_json(&m).unwrap_err();
        let expected = item["expectedError"].as_str().unwrap();
        assert!(
            err.contains(expected),
            "case {} expected {expected}, got {err}",
            item["case"]
        );
    }
}

#[test]
fn pl02_install_update_migration_rollback_permissions_and_safe_mode() {
    let root = temp_root();
    let store = ExtensionStore::open(root.clone());

    // 1. 安装默认禁用，且不抢占用户已有槽位
    let z1 = sample_zip(v1_manifest());
    let perms = vec![
        "ui.player.replace".into(),
        "ui.contribute".into(),
        "playback.read".into(),
        "playback.control".into(),
    ];
    let st = store
        .install_bytes(&z1, "account-1", &perms, "local")
        .unwrap();
    assert_eq!(st.packages.len(), 1);
    assert!(!st.packages[0].enabled);
    assert!(st.selections.desktop.is_empty());

    // 启用并显式选中槽位，写入用户配置
    let st = store
        .set_enabled("org.example.studio", true, "account-1", None)
        .unwrap();
    assert!(st.packages[0].enabled);
    store
        .select_slot(
            "desktop",
            "player.page",
            Some("org.example.studio"),
            "account-1",
        )
        .unwrap();
    let mut custom_cfg = Map::new();
    custom_cfg.insert("density".into(), json!("relaxed"));
    store
        .set_config("org.example.studio", "account-1", custom_cfg)
        .unwrap();

    // 2. 配置迁移失败：保留旧版本与旧配置
    let mut bad_mig = v1_manifest();
    bad_mig["version"] = json!("2.0.0");
    bad_mig["config"] = json!({
        "schemaVersion": 2,
        "defaults": { "layoutDensity": "compact" },
        "migrations": [{ "from": 1, "to": 2, "requireKeys": ["missingKey"] }]
    });
    let z_bad = sample_zip(bad_mig);
    assert!(store
        .install_bytes(&z_bad, "account-1", &perms, "local")
        .unwrap_err()
        .contains("MIGRATION_FAILED"));
    let after_bad = store.get_state("account-1").unwrap();
    assert_eq!(after_bad.packages[0].version, "1.0.0");
    assert_eq!(
        after_bad.packages[0].config.values["density"],
        json!("relaxed")
    );

    // 3. 更新中断（模拟切换后健康检查失败）：自动回滚到 1.0.0 与原配置
    let mut v2 = v1_manifest();
    v2["version"] = json!("2.0.0");
    v2["permissions"] = json!([
        "ui.player.replace",
        "ui.contribute",
        "playback.read",
        "playback.control",
        "lyrics.read"
    ]);
    v2["config"] = json!({
        "schemaVersion": 2,
        "defaults": { "layoutDensity": "compact" },
        "migrations": [{ "from": 1, "to": 2, "rename": { "density": "layoutDensity" } }]
    });
    let z2 = sample_zip(v2.clone());
    let preview = store
        .preview_bytes("v2.ypmplugin", &z2, "account-1")
        .unwrap();
    assert!(preview.is_update);
    assert!(preview.requires_reconfirm);
    assert_eq!(preview.added_permissions, vec!["lyrics.read"]);

    assert!(store
        .install_bytes_with_hook(&z2, "account-1", &perms, "local", Some("after_switch"))
        .is_err());
    let after_rb = store.get_state("account-1").unwrap();
    assert_eq!(after_rb.packages[0].version, "1.0.0");
    assert_eq!(
        after_rb.packages[0].config.values["density"],
        json!("relaxed")
    );

    // 4. 正常更新但未授予新增必填权限 -> 强制重新确认并暂停启用，但新版本与配置迁移成功
    let st = store
        .install_bytes(&z2, "account-1", &perms, "local")
        .unwrap();
    assert_eq!(st.packages[0].version, "2.0.0");
    assert!(!st.packages[0].enabled);
    assert!(st.packages[0].pending_permission_review);
    assert_eq!(st.packages[0].config.schema_version, 2);
    assert_eq!(
        st.packages[0].config.values["layoutDensity"],
        json!("relaxed")
    );
    assert!(store
        .set_enabled("org.example.studio", true, "account-1", None)
        .unwrap_err()
        .contains("PLUGIN_DENIED"));

    // 5. 授予新增权限后可启用；撤销必填权限立即停用且保留撤销记录
    let st = store
        .set_enabled(
            "org.example.studio",
            true,
            "account-1",
            Some(&["lyrics.read".into()]),
        )
        .unwrap();
    assert!(st.packages[0].enabled);

    let st = store
        .update_permissions(
            "org.example.studio",
            "account-1",
            &[],
            &["lyrics.read".into()],
        )
        .unwrap();
    assert!(!st.packages[0].enabled);
    assert_eq!(st.packages[0].revoked_permissions, vec!["lyrics.read"]);

    // 重新授权启用后模拟上次启动未 mark_healthy 崩溃 -> 下次启动自动进安全模式并隔离
    store
        .set_enabled(
            "org.example.studio",
            true,
            "account-1",
            Some(&["lyrics.read".into()]),
        )
        .unwrap();
    drop(store);
    // 首次冷启动会置 boot_pending = true 但不调 mark_healthy
    let crashed = ExtensionStore::open(root.clone());
    assert!(!crashed.get_state("account-1").unwrap().safe_mode);
    drop(crashed);
    // 第二次启动检测到未完成健康检查 -> 自动进入安全模式并隔离
    let recovered = ExtensionStore::open(root.clone());
    let st = recovered.get_state("account-1").unwrap();
    assert!(st.safe_mode);
    assert_eq!(st.quarantined, vec!["org.example.studio"]);
    assert!(!st.packages[0].enabled);

    // 卸载干净且可保留配置，再退出安全模式恢复默认
    let st = recovered
        .uninstall("org.example.studio", "account-1", false)
        .unwrap();
    assert!(st.packages.is_empty());
    assert!(st.selections.desktop.is_empty());
    assert!(config::config_path(&root, "account-1", "org.example.studio").exists());
    fs::remove_dir_all(root).unwrap();
}

fn installed_worker() -> (ExtensionStore, u64) {
    let root = temp_root();
    let store = ExtensionStore::open(root.clone());
    let plugin_id = "org.example.studio";
    let mut manifest = v1_manifest();
    manifest["entry"] = json!({ "worker": "scripts/worker.js" });
    let manifest_bytes = serde_json::to_vec(&manifest).unwrap();
    let view = sample_view();
    let theme = sample_theme();
    let archive = build_test_zip(&[
        ("manifest.json", &manifest_bytes, 8, 0),
        ("views/player.json", &view, 8, 0),
        ("themes/studio.json", &theme, 0, 0),
        ("scripts/worker.js", b"__ypmRegister({});", 0, 0),
    ]);
    let permissions = vec![
        "ui.player.replace".into(),
        "ui.contribute".into(),
        "playback.read".into(),
        "playback.control".into(),
        "storage.own".into(),
    ];
    store
        .install_bytes(&archive, "account-1", &permissions, "local")
        .unwrap();
    let initial = store
        .set_enabled(plugin_id, true, "account-1", None)
        .unwrap();
    (store, initial.packages[0].generation)
}

#[tokio::test]
async fn runtime_change_fences_dispatch_until_permissions_and_global_switches_commit() {
    let (store, generation) = installed_worker();
    let coordinator = RuntimeCoordinator::new();
    let runtime = PluginRuntimeManager::new(runtime::valid_storage_root(store.root_path()));
    let id = "org.example.studio";
    let epoch = runtime.capture_dispatch_epoch(id).unwrap();
    let (script, permissions) = store
        .resolve_worker_launch("account-1", id, generation)
        .unwrap();
    let result = runtime
        .dispatch(
            "account-1",
            id,
            generation,
            script.clone(),
            &permissions,
            "action",
            json!({}),
            None,
        )
        .await;
    assert!(result.ok, "{:?}", result.error);
    assert_eq!(runtime.stats().await.active_instances, 1);

    let (store, coordinator, runtime, current) = tokio::task::spawn_blocking(move || {
        let state = coordinator
            .change_runtime(&runtime, RuntimeUpdate::Plugin(id), || {
                // 撤回权限前注册表仍旧，但此时分发已被阻挡。
                assert!(store
                    .resolve_worker_launch("account-1", id, generation)
                    .is_ok());
                assert_eq!(
                    runtime.capture_dispatch_epoch(id).unwrap_err(),
                    "PLUGIN_UPDATING"
                );
                store.update_permissions(id, "account-1", &[], &["storage.own".into()])
            })
            .unwrap();
        assert!(runtime.capture_dispatch_epoch(id).unwrap() > epoch);
        let current = state.packages[0].generation;
        let stale =
            coordinator.change_runtime(&runtime, RuntimeUpdate::Quarantine(id, epoch), || {
                panic!("旧实例异常不该隔离新实例")
            });
        assert_eq!(stale, Err::<(), _>("STALE_INSTANCE".to_owned()));
        assert_eq!(
            store.quarantine_plugin(id, generation).unwrap_err(),
            "STALE_INSTANCE"
        );
        assert!(store.get_state("account-1").unwrap().quarantined.is_empty());
        (store, coordinator, runtime, current)
    })
    .await
    .unwrap();
    assert_eq!(runtime.stats().await.active_instances, 0);
    let late = runtime
        .dispatch_at_epoch(
            "account-1",
            id,
            generation,
            epoch,
            script,
            &permissions,
            "action",
            json!({}),
            None,
        )
        .await;
    assert_eq!(late.error.as_deref(), Some("STALE_INSTANCE"));
    assert_eq!(runtime.stats().await.active_instances, 0);

    tokio::task::spawn_blocking(move || {
        let before = runtime.capture_dispatch_epoch(id).unwrap();
        coordinator
            .change_runtime(&runtime, RuntimeUpdate::All, || {
                assert_eq!(
                    runtime.capture_dispatch_epoch(id).unwrap_err(),
                    "PLUGIN_UPDATING"
                );
                store.set_scripts_enabled(false, "account-1")
            })
            .unwrap();
        assert!(runtime.capture_dispatch_epoch(id).unwrap() > before);
        assert_eq!(
            store
                .resolve_worker_launch("account-1", id, current)
                .unwrap_err(),
            "SCRIPTS_DISABLED"
        );
        let epoch = runtime.capture_dispatch_epoch(id).unwrap();
        coordinator
            .change_runtime(&runtime, RuntimeUpdate::Quarantine(id, epoch), || {
                store.quarantine_plugin(id, current)
            })
            .unwrap();
        let state = store.get_state("account-1").unwrap();
        assert_eq!(state.quarantined, [id]);
        assert!(!state.packages[0].enabled);
        fs::remove_dir_all(store.root_path()).unwrap();
    })
    .await
    .unwrap();
}

#[test]
fn pl03_profile_and_publisher_grants_gate_hydration_and_worker_launch() {
    let (store, generation) = installed_worker();
    let plugin_id = "org.example.studio";
    assert!(store
        .resolve_worker_launch("account-1", plugin_id, generation)
        .is_ok());

    let other = store.get_state("account-2").unwrap();
    assert!(!other.packages[0].enabled);
    assert!(other.packages[0].pending_permission_review);
    assert!(other.packages[0].granted_permissions.is_empty());
    assert!(store
        .resolve_worker_launch("account-2", plugin_id, generation)
        .unwrap_err()
        .contains("PLUGIN_DENIED"));

    let revoked = store
        .update_permissions(plugin_id, "account-1", &[], &["storage.own".into()])
        .unwrap();
    assert!(revoked.packages[0].enabled);
    assert!(revoked.packages[0].generation > generation);
    assert!(store
        .resolve_worker_launch("account-1", plugin_id, generation)
        .unwrap_err()
        .contains("STALE_INSTANCE"));
    let current_generation = revoked.packages[0].generation;
    let (_, granted) = store
        .resolve_worker_launch("account-1", plugin_id, current_generation)
        .unwrap();
    assert!(!granted.contains("storage.own"));

    store.mutate_registry_for_test(false, |registry| {
        registry
            .permissions
            .get_mut("account-1")
            .unwrap()
            .get_mut(plugin_id)
            .unwrap()
            .publisher = "Other Publisher".into();
    });
    let untrusted = store.get_state("account-1").unwrap();
    assert!(!untrusted.packages[0].enabled);
    assert!(untrusted.packages[0].granted_permissions.is_empty());
    assert!(store
        .resolve_worker_launch("account-1", plugin_id, current_generation)
        .unwrap_err()
        .contains("PLUGIN_DENIED"));
    assert!(store
        .set_enabled(plugin_id, true, "account-1", None)
        .unwrap_err()
        .contains("PLUGIN_DENIED"));
    fs::remove_dir_all(store.root_path()).unwrap();
}

#[test]
fn state_read_does_not_wait_for_permission_commit_or_disk_io() {
    use std::sync::{Arc, Barrier};
    use std::time::{Duration, Instant};

    let (store, _) = installed_worker();
    let store = Arc::new(store);
    let entered = Arc::new(Barrier::new(2));
    let release = Arc::new(Barrier::new(2));

    let entered_hook = Arc::clone(&entered);
    let release_hook = Arc::clone(&release);
    store.set_before_commit_hook(Some(Arc::new(move || {
        entered_hook.wait();
        release_hook.wait();
    })));

    let writer_store = Arc::clone(&store);
    let writer = std::thread::spawn(move || {
        writer_store
            .update_permissions(
                "org.example.studio",
                "account-1",
                &[],
                &["storage.own".into()],
            )
            .unwrap()
    });

    entered.wait();
    let start = Instant::now();
    let snapshot = store.get_state("account-1").unwrap();
    let elapsed = start.elapsed();
    assert!(
        elapsed < Duration::from_millis(500),
        "状态读取不应等待权限落盘，耗时 {:?}",
        elapsed
    );
    assert!(snapshot.packages[0]
        .granted_permissions
        .contains(&"storage.own".to_owned()));

    release.wait();
    let updated = writer.join().unwrap();
    assert!(!updated.packages[0]
        .granted_permissions
        .contains(&"storage.own".to_owned()));
    store.set_before_commit_hook(None);
    fs::remove_dir_all(store.root_path()).unwrap();
}

#[test]
fn concurrent_registry_mutations_serialize_without_lost_updates() {
    use std::sync::{Arc, Barrier};

    let root = temp_root();
    let store = Arc::new(ExtensionStore::open(root.clone()));
    let perms = vec![
        "ui.player.replace".into(),
        "ui.contribute".into(),
        "playback.read".into(),
        "playback.control".into(),
    ];

    let mut m1 = v1_manifest();
    m1["id"] = json!("org.example.alpha");
    m1["optionalPermissions"] = json!(["lyrics.read"]);
    let mut m2 = v1_manifest();
    m2["id"] = json!("org.example.beta");
    m2["optionalPermissions"] = json!(["lyrics.read"]);
    store
        .install_bytes(&sample_zip(m1), "account-1", &perms, "local")
        .unwrap();
    store
        .install_bytes(&sample_zip(m2), "account-1", &perms, "local")
        .unwrap();

    let barrier = Arc::new(Barrier::new(4));
    let mut handles = Vec::new();

    for (plugin_id, profile) in [
        ("org.example.alpha", "account-1"),
        ("org.example.beta", "account-1"),
    ] {
        let s = Arc::clone(&store);
        let b = Arc::clone(&barrier);
        handles.push(std::thread::spawn(move || {
            b.wait();
            s.set_enabled(plugin_id, true, profile, None).unwrap();
        }));
    }

    for (plugin_id, opt_perm) in [
        ("org.example.alpha", "lyrics.read"),
        ("org.example.beta", "lyrics.read"),
    ] {
        let s = Arc::clone(&store);
        let b = Arc::clone(&barrier);
        handles.push(std::thread::spawn(move || {
            b.wait();
            s.update_permissions(plugin_id, "account-1", &[opt_perm.into()], &[])
                .unwrap();
        }));
    }

    for handle in handles {
        handle.join().unwrap();
    }

    let state = store.get_state("account-1").unwrap();
    for id in ["org.example.alpha", "org.example.beta"] {
        let pkg = state.packages.iter().find(|p| p.id == id).unwrap();
        assert!(pkg.enabled, "{id} 启用状态不应丢失");
        assert!(
            pkg.granted_permissions.contains(&"lyrics.read".to_owned()),
            "{id} 权限变更不应丢失"
        );
    }
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn same_version_reinstall_failure_rolls_back_package_config_and_grants() {
    let root = temp_root();
    let store = ExtensionStore::open(root.clone());
    let perms = vec![
        "ui.player.replace".into(),
        "ui.contribute".into(),
        "playback.read".into(),
        "playback.control".into(),
    ];
    store
        .install_bytes(&sample_zip(v1_manifest()), "account-1", &perms, "local")
        .unwrap();
    store
        .set_enabled("org.example.studio", true, "account-1", None)
        .unwrap();
    let mut custom_cfg = Map::new();
    custom_cfg.insert("density".into(), json!("relaxed"));
    store
        .set_config("org.example.studio", "account-1", custom_cfg)
        .unwrap();

    let mut same_ver_modified = v1_manifest();
    same_ver_modified["description"] = json!("Updated same-version build");
    let new_perms = vec![
        "ui.player.replace".into(),
        "ui.contribute".into(),
        "playback.read".into(),
        "playback.control".into(),
        "storage.own".into(),
    ];
    let modified_view = serde_json::to_vec(&json!({
        "type": "Column",
        "children": [{ "type": "TrackInfo" }]
    }))
    .unwrap();
    let z_same = sample_zip_with_view(same_ver_modified, &modified_view);

    for stage in ["after_config", "before_save_registry"] {
        assert!(store
            .install_bytes_with_hook(&z_same, "account-1", &new_perms, "local", Some(stage))
            .is_err());
        let state = store.get_state("account-1").unwrap();
        let pkg = &state.packages[0];
        assert_eq!(pkg.version, "1.0.0");
        assert_eq!(pkg.description, "Declarative test player");
        assert_eq!(pkg.config.values["density"], json!("relaxed"));
        assert!(!pkg.granted_permissions.contains(&"storage.own".to_owned()));
    }
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn crash_after_save_registry_recovers_cleanly_on_restart() {
    let root = temp_root();
    let store = ExtensionStore::open(root.clone());
    let perms = vec![
        "ui.player.replace".into(),
        "ui.contribute".into(),
        "playback.read".into(),
        "playback.control".into(),
    ];
    store
        .install_bytes(&sample_zip(v1_manifest()), "account-1", &perms, "local")
        .unwrap();

    let mut v2 = v1_manifest();
    v2["version"] = json!("2.0.0");
    let z2 = sample_zip(v2);
    assert!(store
        .install_bytes_with_hook(
            &z2,
            "account-1",
            &perms,
            "local",
            Some("crash_after_save_registry")
        )
        .is_err());
    assert!(migration::journal_path(&root).exists());
    drop(store);

    // 模拟配置恢复目标暂时被占用，重启后必须仍能使用同一份事务日志。
    let config = config::config_path(&root, "account-1", "org.example.studio");
    fs::remove_file(&config).unwrap();
    fs::create_dir(&config).unwrap();
    let blocked = ExtensionStore::open(root.clone());
    assert!(blocked.get_state("account-1").unwrap().safe_mode);
    assert!(migration::journal_path(&root).exists());
    assert!(blocked
        .install_bytes(&z2, "account-1", &perms, "local")
        .is_err());
    drop(blocked);
    fs::remove_dir(&config).unwrap();

    let recovered = ExtensionStore::open(root.clone());
    assert!(!migration::journal_path(&root).exists());
    assert!(config.is_file());
    let state = recovered.get_state("account-1").unwrap();
    assert_eq!(state.packages[0].version, "1.0.0");
    fs::remove_dir_all(root).unwrap();
}

fn interface_manifest() -> Value {
    let mut m = v2_manifest();
    m["manifestVersion"] = json!(3);
    m["sdk"] = json!({"min": 3, "max": 3});
    m["contributes"][0]["slot"] = json!("client.interface");
    m["permissions"] = json!([
        "ui.layout.replace",
        "ui.contribute",
        "ui.player.replace",
        "playback.control",
        "playback.read",
        "queue.read",
        "lyrics.read"
    ]);
    m
}

#[test]
fn desktop_interface_installs_default_templates_as_an_external_theme() {
    let manifest = interface_manifest();
    let mut templates = Map::new();
    for source in super::interface::SOURCES {
        let group: Map<String, Value> = serde_json::from_str(source).unwrap();
        templates.extend(group);
    }
    let osd: Value =
        serde_json::from_str(include_str!("../../../contracts/plugins/osd.v3.json")).unwrap();
    let view = json!({"type":"Interface","templates":templates,"osd":osd,
        "rules":[{"target":"menu","selector":"& .item","style":"color:#112233"}]});
    let bytes = sample_zip_with_view(manifest, &serde_json::to_vec(&view).unwrap());
    let pkg = validate_archive(unpack_zip(&bytes).unwrap()).unwrap();
    let root = temp_root();
    let store = ExtensionStore::open(root.clone());
    store
        .install_bytes(&bytes, "guest", &pkg.manifest.permissions, "local")
        .unwrap();
    let snapshot = store
        .apply_theme("desktop", &pkg.manifest.id, "guest")
        .unwrap();
    assert_eq!(
        snapshot.selections.desktop.get("client.interface"),
        Some(&pkg.manifest.id)
    );
    assert_eq!(snapshot.packages[0].views["views/player.json"], view);
    assert!(!snapshot.selections.mobile.contains_key("client.interface"));
    drop(store);
    let reopened = ExtensionStore::open(root.clone());
    assert_eq!(
        reopened.get_state("guest").unwrap().packages[0].views["views/player.json"],
        view
    );
    let restored = reopened.uninstall(&pkg.manifest.id, "guest", true).unwrap();
    assert!(restored.selections.desktop.is_empty());
    let _ = fs::remove_dir_all(root);
}

#[test]
fn desktop_interface_accepts_distributed_default_package() {
    let bytes = include_bytes!("../../../examples/themes/Default.ypmplugin");
    let pkg = validate_archive(unpack_zip(bytes).unwrap()).unwrap();
    let root = temp_root();
    let store = ExtensionStore::open(root.clone());
    store
        .install_bytes(bytes, "guest", &pkg.manifest.permissions, "local")
        .unwrap();
    let state = store
        .apply_theme("desktop", &pkg.manifest.id, "guest")
        .unwrap();
    for key in ["client.interface", "theme.tokens"] {
        assert_eq!(state.selections.desktop.get(key), Some(&pkg.manifest.id));
    }
    let view = &state.packages[0].views["interface.json"];
    for source in super::interface::SOURCES {
        let group: Map<String, Value> = serde_json::from_str(source).unwrap();
        for (name, parts) in group {
            assert_eq!(view["templates"][&name], parts);
        }
    }
    drop(store);
    let _ = fs::remove_dir_all(root);
}

#[test]
fn desktop_interface_validates_nested_parts_permissions_and_rules() {
    let mut manifest: PluginManifest = serde_json::from_value(interface_manifest()).unwrap();
    let check =
        |m: &PluginManifest, v: Value| super::manifest::validate_view(m, "client.interface", &v);
    let valid = json!({"type":"Interface","templates":{"player.bar":[
        {"type":"Row","children":[{"type":"Part","name":"controls"},{"type":"Omit","name":"progress"}]}
    ]}});
    check(&manifest, valid.clone()).unwrap();
    check(&manifest, json!({"type":"Interface","templates":{}})).unwrap();
    for bad in [
        json!({"type":"Interface","templates":{"page.login":[{"type":"Omit","name":"branding"},{"type":"Part","name":"choices"}]}}),
        json!({"type":"Interface","templates":{"player.bar":[{"type":"Part","name":"controls"},{"type":"Part","name":"controls"}]}}),
        json!({"type":"Interface","templates":{"menu.content":[{"type":"When","bind":"show","children":[{"type":"Box","children":[{"type":"Part","name":"items"}]}]}]}}),
        json!({"type":"Interface","templates":{"menu.content":[{"type":"Part","name":"items"},{"type":"Each","bind":"list","children":[{"type":"Each","bind":"item","children":[{"type":"Text"}]}]}]}}),
        json!({"type":"Interface","templates":{"menu.content":[{"type":"Part","name":"items","onclick":"unexpected"}]}}),
        json!({"type":"Interface","templates":{"button.twoTone":[{"type":"Part","name":"icon"},{"type":"Part","name":"label"},{"type":"Button","toggle":"active"}]}}),
        json!({"type":"Interface","templates":{},"osd":{"sizePercent":151}}),
        json!({"type":"Interface","templates":{},"rules":[{"selector":"body","style":"position:fixed"}]}),
    ] {
        assert!(check(&manifest, bad).is_err());
    }
    let mut nested = json!({"type":"Part","name":"items","index":1});
    let menu = |node: Value| json!({"type":"Interface","templates":{"menu.content":[node]}});
    for _ in 1..8 {
        nested = json!({"type":"Box","children":[nested]});
    }
    let animated = |frames: Value| {
        menu(json!({"type":"Glass","frames":frames,"children":[{"type":"Part","name":"items"}]}))
    };
    check(
        &manifest,
        animated(json!([{"x":-320,"opacity":0},{"scale":100}])),
    )
    .unwrap();
    for invalid in [json!([{}]), json!([{},{"y":321}]), json!([{},{"html":1}])] {
        assert!(check(&manifest, animated(invalid)).is_err());
    }
    check(&manifest, menu(nested.clone())).unwrap();
    assert!(check(&manifest, menu(json!({"type":"Box","children":[nested]}))).is_err());
    manifest.permissions.retain(|p| p != "ui.player.replace");
    assert!(check(&manifest, valid).is_err());
    manifest.contributes[0].platform = Some("mobile".into());
    assert!(super::manifest::validate_manifest_json(&manifest).is_err());
}
