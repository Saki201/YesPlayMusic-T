//! Windows 插件联调。测试宿主转发 QuickJS 动作与原生时钟，虚拟设备采集混音后的 PCM。

use super::{prepare_virtual, wait_until, NativeAudioEngine, RangeLoop};
use crate::extensions::archive::build_test_zip;
use crate::extensions::runtime::{valid_storage_root, PluginRuntimeManager};
use crate::extensions::ExtensionStore;
use serde_json::json;

const PLUGIN: &str = "org.example.practice-mode";
const WORKER: &[u8] = include_bytes!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../src/extensions/practiceWorker.js"
));

fn install_practice(store: &ExtensionStore) -> u64 {
    let permissions = ["ui.player.replace", "playback.read", "playback.rangeLoop"];
    let manifest = serde_json::to_vec(&json!({
        "manifestVersion": 1, "id": PLUGIN, "name": "练习模式",
        "version": "0.1.0", "publisher": "Example Studio",
        "sdk": {"min": 1, "max": 1}, "targets": ["windows"],
        "entry": {"worker": "scripts/practice.js"},
        "contributes": [{"slot": "player.page", "platform": "desktop", "view": "views/player.json"}],
        "permissions": permissions, "optionalPermissions": ["storage.own"],
        "config": {"schemaVersion": 1}
    }))
    .unwrap();
    let archive = build_test_zip(&[
        ("manifest.json", &manifest, 8, 0),
        ("views/player.json", br#"{"type":"TrackInfo"}"#, 8, 0),
        ("scripts/practice.js", WORKER, 8, 0),
    ]);
    let mut granted = permissions.map(String::from).to_vec();
    granted.push("storage.own".into());
    store
        .install_bytes(&archive, "guest", &granted, "local")
        .unwrap();
    let state = store.set_enabled(PLUGIN, true, "guest", None).unwrap();
    state.packages[0].generation
}

#[tokio::test]
async fn quickjs_practice_loop_repeats_pcm_then_releases_on_revocation() {
    let root = std::env::temp_dir().join(format!("ypm-practice-{:016x}", rand::random::<u64>()));
    let store = ExtensionStore::open(root.clone());
    let generation = install_practice(&store);
    let (script, grants) = store
        .resolve_worker_launch("guest", PLUGIN, generation)
        .unwrap();
    let runtime = PluginRuntimeManager::new(valid_storage_root(&root));
    let dispatch = |event, payload| {
        runtime.dispatch(
            "guest",
            PLUGIN,
            generation,
            script.clone(),
            &grants,
            event,
            payload,
            None,
        )
    };
    let engine = NativeAudioEngine::new();
    let (id, capture) = prepare_virtual(&engine, 48_000, 96_000, 48_000, 137, true);
    let capture = capture.unwrap();
    let snapshot = || {
        let clock = engine.read_clock(&id).unwrap();
        json!({
            "currentEntryId": "e-1", "playId": "p-1",
            "positionMs": clock.position_ms, "durationMs": clock.duration_ms,
            "playing": clock.playing
        })
    };

    let a = dispatch("action", json!({"command": "setA", "snapshot": snapshot()})).await;
    assert!(a.ok && a.effects.is_empty(), "{a:?}");
    assert_eq!(a.view_state["pointAMs"], 137);
    engine.seek(&id, 1279, 1).unwrap();
    let b = dispatch("action", json!({"command": "setB", "snapshot": snapshot()})).await;
    assert!(b.ok && b.denied_effects.is_empty(), "{b:?}");
    assert_eq!(b.effects.len(), 1);
    let effect = b.effects.into_iter().next().unwrap();
    assert_eq!(effect.kind, "playback.setRangeLoop");
    assert_eq!(effect.payload["expectedEntryId"], "e-1");
    assert_eq!(effect.payload["expectedPlayId"], "p-1");
    let rule: RangeLoop = serde_json::from_value(effect.payload).unwrap();
    assert_eq!(engine.set_range_loop(&id, Some(rule)).unwrap(), 137);
    let mut confirmed = snapshot();
    confirmed["rangeLoop"] = json!({
        "ownerId": PLUGIN, "startMs": rule.start_ms, "endMs": rule.end_ms
    });
    let active = dispatch("snapshot", confirmed).await;
    assert_eq!(active.view_state["pointBMs"], 1279);

    // 每毫秒 48 帧双声道。脚本不再派发事件，原生解码线程独立执行区间循环。
    let period = (1279 - 137) * 96;
    engine.start(&id).unwrap();
    wait_until(|| capture.lock().unwrap().len() >= 2 * period);
    let paused = engine.pause(&id).unwrap();
    assert!(!paused.ended && !paused.decode_failed);
    {
        let mut samples = capture.lock().unwrap();
        assert!(samples[..period].iter().any(|v| v.abs() > 0.1));
        assert_eq!(&samples[..period], &samples[period..2 * period]);
        samples.clear();
    }

    // 宿主先等原生规则清除，再停止沙箱并落盘权限变更。
    let resume_ms = engine.set_range_loop(&id, None).unwrap();
    assert_eq!(resume_ms, paused.position_ms);
    runtime.stop_instance(PLUGIN).await;
    let revoked = store
        .update_permissions(PLUGIN, "guest", &[], &["playback.rangeLoop".into()])
        .unwrap();
    assert!(!revoked.packages[0].enabled);
    assert_eq!(
        store
            .resolve_worker_launch("guest", PLUGIN, generation)
            .unwrap_err(),
        "STALE_INSTANCE"
    );
    assert_eq!(runtime.stats().await.active_instances, 0);

    engine.start(&id).unwrap();
    wait_until(|| engine.read_clock(&id).unwrap().ended);
    assert_eq!(
        capture.lock().unwrap().len(),
        (2000 - resume_ms) as usize * 96
    );
    engine.dispose(None).unwrap();
    assert!(engine.signal_chain().is_none());
    std::fs::remove_dir_all(root).unwrap();
}
