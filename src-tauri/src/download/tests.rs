use super::coordinator::*;
use super::events::*;
use super::metadata::*;
use super::persistence::*;
use super::transfer::*;
use super::*;

fn sample_task() -> DownloadTask {
    DownloadTask {
        id: "t1".into(),
        track_id: "186016".into(),
        title: "晴天".into(),
        artist: "周杰伦".into(),
        album: "叶惠美".into(),
        track_number: Some(3),
        year: Some(2003),
        duration_ms: 269000,
        cover_url: String::new(),
        list_name: "我喜欢的音乐".into(),
        list_index: Some(3),
        folder_mode: String::new(),
        requested_quality: "lossless".into(),
        actual_quality: String::new(),
        source_label: String::new(),
        status: "queued".into(),
        downloaded_bytes: 0,
        total_bytes: 0,
        speed_bytes_per_sec: 0,
        percent: 0.0,
        saved_path: String::new(),
        relative_dir: String::new(),
        ext: String::new(),
        error: String::new(),
        wrote_cover: false,
        wrote_lyric: false,
        wrote_lrc_file: false,
        android_uri: String::new(),
        android_publish_state: String::new(),
        android_publish_mime: String::new(),
        android_publish_name: String::new(),
        android_publish_token: String::new(),
        created_at: 0,
        finished_at: 0,
        run_gen: 0,
        pending_publish_audio: String::new(),
        pending_publish_audio_len: 0,
        pending_publish_audio_id: String::new(),
        pending_publish_audio_md5: String::new(),
        pending_publish_audio_source: PathBuf::new(),
        pending_publish_lrc: String::new(),
        pending_publish_lrc_len: 0,
        pending_publish_lrc_id: String::new(),
        pending_publish_lrc_md5: String::new(),
        pending_publish_audio_temp: None,
        pending_publish_lrc_temp: None,
        pending_publish_root: PathBuf::new(),
        resume_url: String::new(),
        resume_final_url: String::new(),
        resume_etag: String::new(),
        resume_total_bytes: 0,
        resume_part_file: String::new(),
        raw_track: Value::Null,
    }
}

#[test]
fn progress_delta_omits_internal_and_inactive_data() {
    let mut active = sample_task();
    active.status = "downloading".into();
    active.raw_track = json!({ "extra": [1, 2] });
    active.resume_url = "https://example.org/audio".into();
    let mut completed = active.clone();
    completed.status = "completed".into();
    let view = serde_json::to_value(DownloadTaskView::from(&active)).unwrap();
    assert!(view.get("rawTrack").is_none());
    assert!(view.get("resumeUrl").is_none());
    assert!(view.get("pendingPublishAudio").is_none());
    assert!(serde_json::to_value(&active)
        .unwrap()
        .get("rawTrack")
        .is_some());
    let delta = serde_json::to_value(progress_delta(42, 7, &[active, completed])).unwrap();
    assert_eq!(delta["rev"], 42);
    assert_eq!(delta["baseStateRev"], 7);
    assert_eq!(delta["summary"]["completed"], 1);
    let updates = delta["updates"].as_array().unwrap();
    assert_eq!(updates.len(), 1);
    assert_eq!(updates[0].as_object().unwrap().len(), 6);
    assert_eq!(updates[0]["status"], "downloading");
}

#[test]
fn state_payload_captures_monotonic_progress_revision() {
    let mut coord = CoordinatorState::new();
    let snapshot = |coord: &CoordinatorState| {
        serde_json::to_value(state_payload(
            coord,
            DownloadConfig::default(),
            String::new(),
        ))
        .unwrap()
    };
    assert!(next_progress_payload(&mut coord).is_none());
    assert_eq!(snapshot(&coord)["progressRev"], 0);
    let mut task = sample_task();
    task.status = "downloading".into();
    coord.tasks.push(task);
    for (rev, state_rev) in [(1, 4), (2, 5)] {
        coord.state_rev = state_rev;
        coord.tasks[0].downloaded_bytes = rev * 100;
        let frame = next_progress_payload(&mut coord).unwrap();
        let state = snapshot(&coord);
        assert_eq!(frame["rev"], rev);
        assert_eq!(frame["baseStateRev"], state["rev"]);
        assert_eq!(state["progressRev"], rev);
        assert_eq!(state["tasks"][0]["downloadedBytes"], rev * 100);
    }
}

#[test]
fn dedup_keys_are_scoped_to_active_tasks_and_list() {
    let mut queued = sample_task();
    queued.status = "queued".into();
    queued.list_name = "专辑".into();
    let mut completed = queued.clone();
    completed.track_id = "completed".into();
    completed.status = "completed".into();
    let mut other_list = queued.clone();
    other_list.track_id = "other".into();
    other_list.list_name = "另一张专辑".into();
    let key = queued.track_id.clone();
    let mut known = queued_track_ids(&[queued, completed, other_list], "专辑");
    assert!(!known.insert(key));
    assert!(known.insert("completed".into()));
    assert!(known.insert("other".into()));
}

#[test]
fn sanitizes_windows_reserved_names_and_illegal_chars() {
    assert_eq!(sanitize_path_segment("CON", "fb"), "_CON");
    assert_eq!(sanitize_path_segment("nul.txt", "fb"), "_nul.txt");
    assert_eq!(sanitize_path_segment("A/B:C*?<>|", "fb"), "A_B_C_____");
    assert_eq!(sanitize_path_segment("...", "fb"), "fb");
    assert_eq!(sanitize_path_segment("..", "fb"), "fb");
}

#[test]
fn builds_list_and_artist_album_directories_with_per_task_folder_mode() {
    let mut task = sample_task();
    let mut cfg = DownloadConfig::default();
    let (rel, stem) = build_target_rel_dir_and_stem(&task, &cfg);
    assert_eq!(rel, vec!["我喜欢的音乐"]);
    assert_eq!(stem, "周杰伦 - 晴天");

    // 单任务锁定 flat 时不受全局 artist_album 污染
    cfg.folder_mode = "artist_album".into();
    cfg.file_name_format = "index-artist-title".into();
    let (rel2, stem2) = build_target_rel_dir_and_stem(&task, &cfg);
    assert_eq!(rel2, vec!["周杰伦", "叶惠美"]);
    assert_eq!(stem2, "03 - 周杰伦 - 晴天");

    task.folder_mode = "flat".into();
    let (rel3, _) = build_target_rel_dir_and_stem(&task, &cfg);
    assert!(rel3.is_empty());
}

#[test]
fn generates_globally_unique_task_ids_and_fixed_stage_keys() {
    let long_id = "x".repeat(140);
    let a = generate_unique_task_id(&long_id, 1700000000);
    let b = generate_unique_task_id(&long_id, 1700000000);
    assert_ne!(a, b);
    assert_eq!(stage_key_for_task(&a).len(), 16);
    assert_ne!(stage_key_for_task(&a), stage_key_for_task(&b));
}

#[test]
fn validates_strict_content_range_strong_etag_and_login_cookie() {
    assert_eq!(
        parse_content_range_strict("bytes 1024-2047/4096"),
        Some((1024, 2047, 4096))
    );
    assert_eq!(parse_content_range_strict("bytes 1024-2047/*"), None);
    assert_eq!(parse_content_range_strict("bytes */4096"), None);
    assert_eq!(parse_content_range_strict("bytes 2048-1024/4096"), None);
    assert_eq!(parse_content_range_strict("bytes 0-4096/4096"), None);

    assert!(is_strong_etag("\"abc123\""));
    assert!(!is_strong_etag("abc123"));
    assert!(!is_strong_etag("W/\"abc123\""));
    assert!(!is_strong_etag("w/\"abc123\""));
    assert!(!is_strong_etag("   "));

    assert!(has_login_cookie("NMTID=1; MUSIC_U=deadbeef; __csrf=xyz"));
    assert!(!has_login_cookie("NMTID=1; __csrf=xyz"));
    assert!(!has_login_cookie("MUSIC_U=; __csrf=xyz"));
}

#[test]
fn cross_volume_publish_fallback_copies_and_cleans_up_without_overwriting() {
    let tmp_dir = std::env::temp_dir().join(format!(
        "ypm_dl_target_volume_{}_{}",
        std::process::id(),
        NEXT_TASK_SEQ.fetch_add(1, Ordering::Relaxed)
    ));
    let target = tmp_dir.join("target");
    fs::create_dir_all(&target).unwrap();
    let stage = tmp_dir.join("stage");
    let dest = target.join("track.flac");
    fs::write(&stage, b"complete-audio").unwrap();

    // 直接走目标卷暂存路径，使测试无需第二块磁盘。
    let root = fs::canonicalize(&target).unwrap();
    let temp = stage_publish_file(
        &root,
        TempKind::Audio,
        |file| io::copy(&mut fs::File::open(&stage)?, file).map(|_| ()),
        |_| Ok(()),
    )
    .unwrap();
    publish_file(&temp.path, &dest, &temp.id).unwrap();
    assert_eq!(fs::read(&dest).unwrap(), b"complete-audio");
    assert_eq!(file_identity(&dest).as_deref(), Some(temp.id.as_str()));
    fs::write(&stage, b"another-track").unwrap();
    assert_eq!(fs::read(&dest).unwrap(), b"complete-audio");
    assert_eq!(
        publish_file(&temp.path, &dest, &temp.id)
            .unwrap_err()
            .kind(),
        ErrorKind::AlreadyExists
    );
    assert_eq!(fs::read(&dest).unwrap(), b"complete-audio");
    assert!(recover_publish_temp(&temp, Some(&root)));
    assert_eq!(fs::read_dir(&target).unwrap().count(), 1);
    fs::remove_dir_all(&tmp_dir).unwrap();
}

#[cfg(any(
    windows,
    target_os = "linux",
    target_os = "android",
    target_vendor = "apple"
))]
#[test]
fn rename_fallback_never_replaces_an_existing_destination() {
    let tmp_dir = std::env::temp_dir().join(format!(
        "ypm_dl_rename_{}_{}",
        std::process::id(),
        NEXT_TASK_SEQ.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir(&tmp_dir).unwrap();
    let temp = tmp_dir.join("temp");
    let dest = tmp_dir.join("track.flac");
    fs::write(&temp, b"new").unwrap();
    fs::write(&dest, b"old").unwrap();
    assert_eq!(
        rename_without_overwrite(&temp, &dest).unwrap_err().kind(),
        ErrorKind::AlreadyExists
    );
    assert_eq!(fs::read(&dest).unwrap(), b"old");
    assert_eq!(fs::read(&temp).unwrap(), b"new");
    fs::remove_file(&dest).unwrap();
    rename_without_overwrite(&temp, &dest).unwrap();
    assert_eq!(fs::read(&dest).unwrap(), b"new");
    assert!(!temp.exists());
    fs::remove_dir_all(&tmp_dir).unwrap();
}

#[test]
fn recover_pending_audio_checks_root_and_length_before_removing() {
    let tmp_dir = std::env::temp_dir().join(format!(
        "ypm_dl_wal_{}_{}",
        std::process::id(),
        NEXT_TASK_SEQ.fetch_add(1, Ordering::Relaxed)
    ));
    let target = tmp_dir.join("target");
    fs::create_dir_all(&target).unwrap();
    let root = fs::canonicalize(&target).unwrap();
    let outside = tmp_dir.join("outside.flac");
    let pending = target.join("pending.flac");
    fs::write(&outside, b"other").unwrap();
    fs::write(&pending, b"audio").unwrap();

    let outside_id = file_identity(&outside).unwrap();
    let id = file_identity(&pending).unwrap();
    assert!(recover_pending_file(
        &outside,
        Some(&root),
        5,
        &outside_id,
        ""
    ));
    assert!(recover_pending_file(&pending, Some(&root), 10, &id, ""));
    assert!(recover_pending_file(&pending, Some(&root), 0, &id, ""));
    assert!(outside.exists());
    assert!(pending.exists());
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        use windows::Win32::Storage::FileSystem::{FILE_SHARE_READ, FILE_SHARE_WRITE};

        let opened = OpenOptions::new()
            .read(true)
            .share_mode((FILE_SHARE_READ | FILE_SHARE_WRITE).0)
            .open(&pending)
            .unwrap();
        assert!(!recover_pending_file(&pending, Some(&root), 5, &id, ""));
        assert!(pending.exists());
        drop(opened);
    }
    assert!(recover_pending_file(&pending, Some(&root), 5, &id, ""));
    assert!(!pending.exists());
    assert!(recover_pending_file(&pending, Some(&root), 5, &id, ""));
    fs::remove_dir_all(&tmp_dir).unwrap();
}

#[test]
fn wal_recovery_handles_fat_rename_via_digest_and_pre_create_temps() {
    let tmp_dir = std::env::temp_dir().join(format!(
        "ypm_dl_fat_{}_{}",
        std::process::id(),
        NEXT_TASK_SEQ.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir(&tmp_dir).unwrap();
    let root = fs::canonicalize(&tmp_dir).unwrap();

    // 1. 第三方在预检查后抢先写入相同内容的文件（此时发布源文件仍在）：即使长度+MD5一致也绝不误删
    let third_party_same = root.join("same-content-foreign.flac");
    let existing_source = root.join(".ypm-pub-aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa.tmp");
    fs::write(&third_party_same, b"owned-flac-payload").unwrap();
    fs::write(&existing_source, b"owned-flac-payload").unwrap();
    let owned_md5 = hex::encode(Md5::digest(b"owned-flac-payload"));
    let mut same_task = sample_task();
    same_task.pending_publish_root = root.clone();
    same_task.pending_publish_audio = third_party_same.to_string_lossy().into_owned();
    same_task.pending_publish_audio_len = b"owned-flac-payload".len() as u64;
    same_task.pending_publish_audio_id = file_identity(&existing_source).unwrap();
    same_task.pending_publish_audio_md5 = owned_md5.clone();
    same_task.pending_publish_audio_source = existing_source.clone();
    assert!(recover_publish_task(&mut same_task, Some(&root)));
    assert_eq!(fs::read(&third_party_same).unwrap(), b"owned-flac-payload");

    // 2. 模拟 FAT 重命名消耗源文件且改变 FileIndex：源文件已不存在 + 长度+MD5完全匹配的自有文件应被清理
    let owned = root.join("long-fat-track-name.flac");
    let consumed_source = root.join(".ypm-pub-bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb.tmp");
    fs::write(&owned, b"owned-flac-payload").unwrap();
    let mut fat_task = sample_task();
    fat_task.pending_publish_root = root.clone();
    fat_task.pending_publish_audio = owned.to_string_lossy().into_owned();
    fat_task.pending_publish_audio_len = b"owned-flac-payload".len() as u64;
    fat_task.pending_publish_audio_id = "win:00000000:0000000000000001".into();
    fat_task.pending_publish_audio_md5 = owned_md5.clone();
    fat_task.pending_publish_audio_source = consumed_source;
    assert!(recover_publish_task(&mut fat_task, Some(&root)));
    assert!(!owned.exists());

    // 3. 同长度但内容不同的第三方文件，即使源文件已消耗也绝不误删
    let foreign = root.join("foreign-track.flac");
    fs::write(&foreign, b"other-flac-payload").unwrap();
    assert!(recover_pending_file(
        &foreign,
        Some(&root),
        b"other-flac-payload".len() as u64,
        "win:00000000:0000000000000001",
        &owned_md5,
    ));
    assert_eq!(fs::read(&foreign).unwrap(), b"other-flac-payload");

    // 4. 创建前预登记窗口崩溃：自有 0 字节随机暂存清理，非空或非自有命名保留
    let empty_tmp = root.join(".ypm-pub-0123456789abcdef0123456789abcdef.tmp");
    let nonempty_tmp = root.join(".ypm-pub-fedcba9876543210fedcba9876543210.tmp");
    let user_empty = root.join("user-empty.tmp");
    fs::write(&empty_tmp, b"").unwrap();
    fs::write(&nonempty_tmp, b"x").unwrap();
    fs::write(&user_empty, b"").unwrap();
    assert!(recover_publish_temp(
        &PublishTemp {
            path: empty_tmp.clone(),
            id: String::new(),
            pre_create: true,
            len: None,
            md5: String::new(),
        },
        Some(&root)
    ));
    assert!(!empty_tmp.exists());
    assert!(recover_publish_temp(
        &PublishTemp {
            path: nonempty_tmp.clone(),
            id: String::new(),
            pre_create: true,
            len: None,
            md5: String::new(),
        },
        Some(&root)
    ));
    assert!(nonempty_tmp.exists());
    assert!(recover_publish_temp(
        &PublishTemp {
            path: user_empty.clone(),
            id: String::new(),
            pre_create: true,
            len: None,
            md5: String::new(),
        },
        Some(&root)
    ));
    assert!(user_empty.exists());
    fs::remove_dir_all(&tmp_dir).unwrap();
}

#[test]
fn wal_recovery_preserves_third_party_destinations_and_cleans_owned_temps() {
    let tmp_dir = std::env::temp_dir().join(format!(
        "ypm_dl_owned_{}_{}",
        std::process::id(),
        NEXT_TASK_SEQ.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir(&tmp_dir).unwrap();
    let root = fs::canonicalize(&tmp_dir).unwrap();
    let audio = root.join("track.flac");
    let lrc = root.join("track.lrc");
    let mut task = sample_task();
    task.pending_publish_root = root.clone();
    task.pending_publish_audio = audio.to_string_lossy().into_owned();
    task.pending_publish_audio_len = 5;
    task.pending_publish_lrc = lrc.to_string_lossy().into_owned();
    task.pending_publish_lrc_len = 5;
    for kind in [TempKind::Audio, TempKind::Lrc] {
        stage_publish_file(
            &root,
            kind,
            |file| {
                file.write_all(b"partial")?;
                Err(io::Error::other("模拟写入中断"))
            },
            |temp| {
                match kind {
                    TempKind::Audio => {
                        task.pending_publish_audio_id = temp.id.clone();
                        task.pending_publish_audio_temp = Some(temp.clone());
                    }
                    TempKind::Lrc => {
                        task.pending_publish_lrc_id = temp.id.clone();
                        task.pending_publish_lrc_temp = Some(temp.clone());
                    }
                }
                Ok(())
            },
        )
        .unwrap_err();
    }
    fs::write(&audio, b"other").unwrap();
    fs::write(&lrc, b"lyric").unwrap();
    let audio_temp = task
        .pending_publish_audio_temp
        .as_ref()
        .unwrap()
        .path
        .clone();
    let lrc_temp = task.pending_publish_lrc_temp.as_ref().unwrap().path.clone();
    // 保持原 inode 存在，同时以第三方文件替换歌词暂存路径。
    fs::rename(&lrc_temp, root.join("original-lrc.tmp")).unwrap();
    fs::write(&lrc_temp, b"third party").unwrap();
    assert!(recover_publish_task(&mut task, None));
    assert!(!has_publish_wal(&task));
    assert!(!audio_temp.exists());
    assert_eq!(fs::read(&lrc_temp).unwrap(), b"third party");
    assert_eq!(fs::read(&audio).unwrap(), b"other");
    assert_eq!(fs::read(&lrc).unwrap(), b"lyric");
    fs::remove_dir_all(&tmp_dir).unwrap();
}

#[test]
fn legacy_wal_without_identity_keeps_existing_files() {
    let tmp_dir = std::env::temp_dir().join(format!(
        "ypm_dl_legacy_{}_{}",
        std::process::id(),
        NEXT_TASK_SEQ.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir(&tmp_dir).unwrap();
    let root = fs::canonicalize(&tmp_dir).unwrap();
    let audio = root.join("track.flac");
    let lrc = root.join("track.lrc");
    fs::write(&audio, b"audio").unwrap();
    fs::write(&lrc, b"lyric").unwrap();
    let mut legacy = serde_json::to_value(sample_task()).unwrap();
    legacy["pendingPublishAudio"] = json!(audio);
    legacy["pendingPublishAudioLen"] = json!(5);
    legacy["pendingPublishLrc"] = json!(lrc);
    for key in [
        "pendingPublishAudioId",
        "pendingPublishAudioMd5",
        "pendingPublishLrcLen",
        "pendingPublishLrcId",
        "pendingPublishLrcMd5",
        "pendingPublishAudioTemp",
        "pendingPublishLrcTemp",
        "pendingPublishRoot",
    ] {
        legacy.as_object_mut().unwrap().remove(key);
    }
    let mut task = serde_json::from_value(legacy).unwrap();
    assert!(recover_publish_task(&mut task, Some(&root)));
    assert!(!has_publish_wal(&task));
    assert_eq!(fs::read(&audio).unwrap(), b"audio");
    assert_eq!(fs::read(&lrc).unwrap(), b"lyric");
    fs::remove_dir_all(&tmp_dir).unwrap();
}

#[test]
fn publish_unique_dest_pair_atomic_avoids_audio_and_lrc_overwrite() {
    let tmp_dir = std::env::temp_dir().join(format!(
        "ypm_dl_pair_{}_{}",
        std::process::id(),
        NEXT_TASK_SEQ.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = fs::create_dir_all(&tmp_dir);
    let stage_file = tmp_dir.join(".ypm-pub-test.tmp");
    fs::write(&stage_file, b"new-audio-bytes").unwrap();
    // 预先存在同名 .lrc 与同名 (2).flac，应跳过冲突落盘到 (3)，绝不覆盖既有文件
    fs::write(tmp_dir.join("周杰伦 - 晴天.lrc"), b"existing-lrc").unwrap();
    fs::write(tmp_dir.join("周杰伦 - 晴天 (2).flac"), b"existing-audio").unwrap();

    let root = fs::canonicalize(&tmp_dir).unwrap();
    let text = "[00:01.00]晴天";
    let mut temp = stage_publish_file(
        &root,
        TempKind::Lrc,
        |file| file.write_all(text.as_bytes()),
        |_| Ok(()),
    )
    .unwrap();
    let mut task = sample_task();
    task.pending_publish_audio_id = file_identity(&stage_file).unwrap();
    task.pending_publish_audio_len = b"new-audio-bytes".len() as u64;
    task.pending_publish_audio_md5 = hex::encode(Md5::digest(b"new-audio-bytes"));
    task.pending_publish_lrc_id = temp.id.clone();
    task.pending_publish_lrc_len = text.len() as u64;
    task.pending_publish_lrc_md5 = hex::encode(Md5::digest(text.as_bytes()));
    let mut destinations = publish_destinations(&root, "周杰伦 - 晴天", "flac", true);
    let mut publish = |audio: &Path, lrc: &Path| {
        task.pending_publish_audio = audio.to_string_lossy().into_owned();
        task.pending_publish_lrc = lrc.to_string_lossy().into_owned();
        publish_exact_dest_pair_atomic(&stage_file, Some(&mut temp), &task, &root)
    };
    for _ in 0..2 {
        let (audio, lrc) = destinations.next().unwrap();
        assert!(matches!(
            publish(&audio, &lrc.unwrap()),
            Err(ExactPublishErr::AlreadyExists)
        ));
    }
    let (audio_p, lrc_p) = destinations.next().unwrap();
    let lrc_p = lrc_p.unwrap();
    publish(&audio_p, &lrc_p).unwrap();
    assert_eq!(file_identity(&lrc_p).as_deref(), Some(temp.id.as_str()));
    assert_eq!(
        audio_p.file_name().and_then(|s| s.to_str()),
        Some("周杰伦 - 晴天 (3).flac")
    );
    assert_eq!(
        lrc_p.file_name().and_then(|s| s.to_str()),
        Some("周杰伦 - 晴天 (3).lrc")
    );
    assert_eq!(fs::read(&audio_p).unwrap(), b"new-audio-bytes");
    assert_eq!(
        fs::read(&lrc_p).unwrap(),
        b"[00:01.00]\xe6\x99\xb4\xe5\xa4\xa9"
    );
    assert_eq!(
        fs::read(tmp_dir.join("周杰伦 - 晴天.lrc")).unwrap(),
        b"existing-lrc"
    );
    assert_eq!(
        fs::read(tmp_dir.join("周杰伦 - 晴天 (2).flac")).unwrap(),
        b"existing-audio"
    );
    assert!(recover_publish_task(&mut task, Some(&root)));
    assert!(!audio_p.exists());
    assert!(!lrc_p.exists());
    let _ = fs::remove_dir_all(&tmp_dir);
}

#[test]
fn probes_audio_containers_and_rejects_html_json() {
    assert_eq!(
        probe_audio_container(b"fLaC\x00\x00\x00\x22\x10\x00\x10\x00")
            .unwrap()
            .ext,
        "flac"
    );
    assert_eq!(
        probe_audio_container(b"ID3\x03\x00\x00\x00\x00\x00\x00\xff\xfb\x90\x00")
            .unwrap()
            .ext,
        "mp3"
    );
    assert_eq!(
        probe_audio_container(b"\x00\x00\x00\x18ftypM4A \x00\x00\x00\x00")
            .unwrap()
            .ext,
        "m4a"
    );
    assert!(probe_audio_container(b"<!doctype html><html>403</html>").is_err());
    assert!(probe_audio_container(b"{\"code\":404,\"msg\":\"no\"}").is_err());
}

#[test]
fn lofty_writes_and_reads_back_flac_tags_cover_and_lyrics() {
    // 构造一个合法的最小 FLAC 容器（fLaC + STREAMINFO 34 bytes，last-metadata-block=1）
    let mut flac = Vec::new();
    flac.extend_from_slice(b"fLaC");
    flac.push(0x80); // last block=1, type=0 (STREAMINFO)
    flac.extend_from_slice(&[0x00, 0x00, 0x22]); // length = 34
    let mut streaminfo = [0u8; 34];
    streaminfo[0..2].copy_from_slice(&4096u16.to_be_bytes());
    streaminfo[2..4].copy_from_slice(&4096u16.to_be_bytes());
    // 44100 Hz (20 bits), 2 channels (3 bits: 1), 16 bps (5 bits: 15)
    streaminfo[10] = 0x0A;
    streaminfo[11] = 0xC4;
    streaminfo[12] = 0x42;
    streaminfo[13] = 0xF0;
    flac.extend_from_slice(&streaminfo);

    // 生成一张最小合法 2x2 PNG 作为封面
    let mut png_bytes = Cursor::new(Vec::new());
    let img = image::RgbImage::from_pixel(2, 2, image::Rgb([51, 94, 234]));
    img.write_to(&mut png_bytes, image::ImageFormat::Png)
        .unwrap();
    let cover_bytes = png_bytes.into_inner();

    let tmp_dir = std::env::temp_dir().join(format!("ypm_dl_test_{}", std::process::id()));
    let _ = fs::create_dir_all(&tmp_dir);
    let flac_path = tmp_dir.join("test_tag.flac");
    fs::write(&flac_path, &flac).unwrap();

    let input = AudioTagInput {
        title: "晴天".into(),
        artist: "周杰伦".into(),
        album: "叶惠美".into(),
        track_number: Some(3),
        year: Some(2003),
        cover: Some(Arc::new((cover_bytes.clone(), MimeType::Png))),
        lyric: Some("[00:01.00]故事的小黄花".into()),
    };

    let outcome = write_audio_tags_blocking(&flac_path, &input).expect("write FLAC tags");
    assert!(outcome.wrote_cover);
    assert!(outcome.wrote_lyric);

    // 用 lofty 重新读回验证（与 local_music.rs 同路径）
    let read_back = Probe::open(&flac_path).unwrap().read().unwrap();
    let tag = read_back.primary_tag().unwrap();
    assert_eq!(tag.title().as_deref(), Some("晴天"));
    assert_eq!(tag.artist().as_deref(), Some("周杰伦"));
    assert_eq!(tag.album().as_deref(), Some("叶惠美"));
    assert_eq!(tag.track(), Some(3));
    assert_eq!(tag.year(), Some(2003));
    assert_eq!(
        tag.get_string(&ItemKey::Lyrics),
        Some("[00:01.00]故事的小黄花")
    );
    assert_eq!(tag.pictures().len(), 1);
    assert_eq!(tag.pictures()[0].data(), cover_bytes.as_slice());

    // 同时验证 MP3 ID3v2.3 标签、封面与内嵌歌词写入回读
    let mp3_path = tmp_dir.join("test_tag.mp3");
    // 连续 2 个合法 MPEG1 Layer III 128kbps 44.1kHz 静音帧（每帧 417 字节）
    let mut frame = vec![0u8; 417];
    frame[0] = 0xFF;
    frame[1] = 0xFB;
    frame[2] = 0x90;
    frame[3] = 0x00;
    let mut mp3 = Vec::with_capacity(834);
    mp3.extend_from_slice(&frame);
    mp3.extend_from_slice(&frame);
    fs::write(&mp3_path, &mp3).unwrap();

    let mp3_out = write_audio_tags_blocking(&mp3_path, &input).expect("write MP3 ID3v2 tags");
    assert!(mp3_out.wrote_cover);
    assert!(mp3_out.wrote_lyric);
    let read_mp3 = Probe::open(&mp3_path).unwrap().read().unwrap();
    let mp3_tag = read_mp3.primary_tag().unwrap();
    assert_eq!(mp3_tag.title().as_deref(), Some("晴天"));
    assert_eq!(mp3_tag.artist().as_deref(), Some("周杰伦"));
    assert_eq!(mp3_tag.album().as_deref(), Some("叶惠美"));
    assert_eq!(
        mp3_tag.get_string(&ItemKey::Lyrics),
        Some("[00:01.00]故事的小黄花")
    );
    assert_eq!(mp3_tag.pictures().len(), 1);

    let _ = fs::remove_dir_all(&tmp_dir);
}

fn make_sample_task(idx: usize) -> DownloadTask {
    serde_json::from_value(json!({
        "id": format!("dl_track_{idx}_1700000000_{idx}_abcd"),
        "trackId": format!("{}", 100000 + idx),
        "title": format!("测试歌曲 {idx}"),
        "artist": if idx % 2 == 0 { format!("歌手 {idx}") } else { String::new() },
        "album": "",
        "durationMs": 215_000,
        "coverUrl": "",
        "listName": "默认歌单",
        "listIndex": idx as u32,
        "folderMode": "list",
        "requestedQuality": "lossless",
        "actualQuality": "",
        "sourceLabel": "",
        "status": if idx % 5 == 0 { "downloading" } else { "queued" },
        "downloadedBytes": if idx % 5 == 0 { 1_048_576 } else { 0 },
        "totalBytes": if idx % 5 == 0 { 10_485_760 } else { 0 },
        "speedBytesPerSec": if idx % 5 == 0 { 524_288 } else { 0 },
        "percent": if idx % 5 == 0 { 10.0 } else { 0.0 },
        "savedPath": "",
        "relativeDir": "",
        "ext": "",
        "error": "",
        "wroteCover": false,
        "wroteLyric": false,
        "wroteLrcFile": false,
        "createdAt": 1_700_000_000 + idx as u64,
        "finishedAt": 0,
        "runGen": 1
    }))
    .expect("构造测试 DownloadTask")
}

#[test]
fn persistence_retry_recovers_from_transient_write_errors() {
    let tmp = std::env::temp_dir().join(format!(
        "ypm_dl_retry_test_{}",
        NEXT_TASK_SEQ.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = fs::create_dir_all(&tmp);
    let path = tmp.join("download-queue.json");
    let tasks = vec![make_sample_task(1), make_sample_task(2)];
    let metrics = PersistenceMetrics::default();
    let mut attempts = 0usize;

    let res = write_tasks_to_path_with_retry(
        &path,
        &tasks,
        &[1, 1, 1],
        |p, bytes| {
            attempts += 1;
            if attempts < 3 {
                return Err(format!("模拟磁盘暂不可用 #{attempts}"));
            }
            settings::atomic_write_bytes(p, bytes)
        },
        Some(&metrics),
    );
    assert!(res.is_ok(), "第 3 次重试应成功落盘: {res:?}");
    assert_eq!(attempts, 3);
    assert_eq!(metrics.full_serializations.load(Ordering::Relaxed), 1);
    assert_eq!(metrics.flush_retries.load(Ordering::Relaxed), 2);
    assert_eq!(metrics.disk_writes.load(Ordering::Relaxed), 1);

    let reloaded: Vec<DownloadTask> = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    assert_eq!(reloaded.len(), 2);
    assert_eq!(reloaded[0].id, tasks[0].id);

    let _ = fs::remove_dir_all(&tmp);
}

#[tokio::test]
async fn pause_resume_cancel_and_restart_keep_only_valid_parts() {
    let dir = std::env::temp_dir().join(format!("ypm-restart-{:016x}", rand::random::<u64>()));
    let stage = dir.join("stage");
    fs::create_dir_all(&stage).unwrap();
    let path = dir.join(QUEUE_FILE_NAME);
    let part = stage.join("download.part");
    fs::write(&part, b"partial").unwrap();
    let mut task = sample_task();
    task.status = "downloading".into();
    task.resume_url = "https://example.test/source".into();
    task.resume_final_url = "https://example.test/file".into();
    task.resume_etag = r#""v1""#.into();
    task.resume_total_bytes = 20;
    task.resume_part_file = part.to_string_lossy().into_owned();
    fs::write(&path, b"[").unwrap();
    assert!(recover_tasks(&path, &stage, None).is_err());
    assert!(part.exists());
    fs::write(&path, serde_json::to_vec(&[task]).unwrap()).unwrap();
    let (tasks, changed) = recover_tasks(&path, &stage, None).unwrap();
    assert!(changed);
    assert_eq!(tasks[0].status, "paused");
    let mut coord = CoordinatorState::new();
    coord.tasks = tasks;
    let id = coord.tasks[0].id.clone();
    let (cancel, signal) = watch::channel(false);
    coord.active_workers.insert(id.clone());
    coord.active_cancels.insert(id.clone(), (0, cancel));
    coord.resume_task(&id);
    coord.pause_task(&id);
    assert!(*signal.borrow());
    assert!(!coord.pending_resume.contains(&id));
    coord.resume_task(&id);
    assert!(coord.pending_resume.contains(&id));
    let queue = Mutex::new(coord);
    let writer = QueuePersistence::new();
    let first = writer.mark_dirty();
    let last = writer.mark_dirty();
    let wait = async {
        writer.wait_for_flush(first).await.unwrap();
        writer.wait_for_flush(last).await.unwrap();
    };
    tokio::join!(wait, async { writer.flush(&path, &queue).unwrap() });
    assert_eq!(writer.metrics.disk_writes.load(Ordering::Relaxed), 1);
    let (mut tasks, _) = recover_tasks(&path, &stage, None).unwrap();
    let task = &mut tasks[0];
    assert_eq!(task.status, "queued");
    assert_eq!(resume_offset(task, &task.resume_url).await, Some(7));
    assert_eq!(resume_offset(task, "different").await, None);
    task.resume_etag = r#"W/"v1""#.into();
    assert_eq!(resume_offset(task, &task.resume_url).await, None);
    let mut coord = queue.into_inner().unwrap();
    assert_eq!(coord.cancel_task(&id), None);
    assert!(!coord.pending_resume.contains(&id));
    assert_eq!(coord.tasks[0].status, "cancelled");
    fs::write(&path, serde_json::to_vec(&coord.tasks).unwrap()).unwrap();
    let (cancelled, _) = recover_tasks(&path, &stage, None).unwrap();
    assert_eq!(cancelled[0].status, "cancelled");
    assert!(!part.exists());
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn legacy_queue_json_deserializes_with_full_compatibility() {
    // 旧格式 JSON（缺少部分新增/可选字段）必须可无损反序列化
    let legacy = json!([{
        "id": "dl_123_1700000000_1_aaaa",
        "trackId": "123",
        "title": "旧版任务",
        "artist": "周杰伦",
        "album": "叶惠美",
        "durationMs": 200000,
        "coverUrl": "",
        "listName": "我喜欢的音乐",
        "folderMode": "list",
        "requestedQuality": "lossless",
        "actualQuality": "",
        "sourceLabel": "",
        "status": "paused",
        "downloadedBytes": 1024,
        "totalBytes": 4096,
        "speedBytesPerSec": 0,
        "percent": 25.0,
        "savedPath": "",
        "relativeDir": "",
        "ext": "flac",
        "error": "",
        "wroteCover": false,
        "wroteLyric": false,
        "wroteLrcFile": false,
        "createdAt": 1700000000,
        "finishedAt": 0,
        "runGen": 2
    }]);
    let tasks: Vec<DownloadTask> = serde_json::from_value(legacy).unwrap();
    assert_eq!(tasks.len(), 1);
    assert_eq!(tasks[0].status, "paused");
    assert_eq!(tasks[0].downloaded_bytes, 1024);
    assert_eq!(tasks[0].android_publish_state, "");
    assert!(tasks[0].pending_publish_audio_temp.is_none());
}

#[test]
fn phase3_stress_benchmark_before_vs_after() {
    // 模拟 4 个并行调用方在一个合并窗口内暂停 80 项队列中的 60 个任务。
    // 与实际调用一致，外层事务串行，队列内锁只保护状态变更和取快照。
    let tmp = std::env::temp_dir().join(format!("ypm-dl-bench-{:016x}", rand::random::<u64>()));
    fs::create_dir(&tmp).unwrap();
    let before_path = tmp.join("before-queue.json");
    let after_path = tmp.join("after-queue.json");
    let threads = 4usize;
    let ops_per_thread = 15usize;
    let total_mutations = threads * ops_per_thread;
    let run = |path: &Path, batch: bool| {
        let mut state = CoordinatorState::new();
        state.tasks = (0..80).map(make_sample_task).collect();
        let queue = Mutex::new(state);
        let transaction = tokio::sync::Mutex::new(());
        let persistence = QueuePersistence::new();
        let barrier = std::sync::Barrier::new(threads);
        let wait_ns = AtomicU64::new(0);
        std::thread::scope(|scope| {
            for worker in 0..threads {
                let worker_id = worker;
                let mutate = |idx: usize| {
                    let start = Instant::now();
                    let _transaction = transaction.blocking_lock();
                    wait_ns.fetch_add(start.elapsed().as_nanos() as u64, Ordering::Relaxed);
                    {
                        let mut coord = queue.lock().unwrap();
                        let task = &mut coord.tasks[idx];
                        task.status = "paused".into();
                        task.speed_bytes_per_sec = 0;
                    }
                    persistence.mark_dirty();
                    if !batch {
                        persistence.flush(path, &queue).unwrap();
                    }
                };
                let barrier = &barrier;
                scope.spawn(move || {
                    barrier.wait();
                    for op in 0..ops_per_thread {
                        mutate(worker_id * ops_per_thread + op);
                    }
                });
            }
        });
        persistence.flush(path, &queue).unwrap();
        assert!(!persistence.has_pending());
        let metrics = &persistence.metrics;
        (
            wait_ns.load(Ordering::Relaxed) / 1000,
            metrics.disk_writes.load(Ordering::Relaxed),
            metrics.full_serializations.load(Ordering::Relaxed),
        )
    };
    let (b_lock_us, b_writes, b_ser) = run(&before_path, false);
    let (a_lock_us, a_writes, a_ser) = run(&after_path, true);
    let latest = fs::read(&after_path).unwrap();
    assert_eq!(fs::read(&before_path).unwrap(), latest);
    let after_tasks: Vec<DownloadTask> = serde_json::from_slice(&latest).unwrap();
    assert!(after_tasks[..total_mutations]
        .iter()
        .all(|t| t.status == "paused"));

    // 旧版 DownloadTaskView 序列化所有字段（与 DownloadTask 等价但无内部字段，这里构造未省略空字段的 JSON 对照）
    let legacy_ipc_views: Vec<Value> = after_tasks
        .iter()
        .map(|t| {
            json!({
                "id": t.id, "trackId": t.track_id, "title": t.title, "artist": t.artist,
                "album": t.album, "trackNumber": t.track_number, "year": t.year,
                "durationMs": t.duration_ms, "coverUrl": t.cover_url, "listName": t.list_name,
                "listIndex": t.list_index, "folderMode": t.folder_mode,
                "requestedQuality": t.requested_quality, "actualQuality": t.actual_quality,
                "sourceLabel": t.source_label, "status": t.status,
                "downloadedBytes": t.downloaded_bytes, "totalBytes": t.total_bytes,
                "speedBytesPerSec": t.speed_bytes_per_sec, "percent": t.percent,
                "savedPath": t.saved_path, "relativeDir": t.relative_dir, "ext": t.ext,
                "error": t.error, "wroteCover": t.wrote_cover, "wroteLyric": t.wrote_lyric,
                "wroteLrcFile": t.wrote_lrc_file, "androidUri": t.android_uri,
                "androidPublishState": t.android_publish_state,
                "androidPublishMime": t.android_publish_mime,
                "androidPublishName": t.android_publish_name,
                "androidPublishToken": t.android_publish_token,
                "createdAt": t.created_at, "finishedAt": t.finished_at, "runGen": t.run_gen
            })
        })
        .collect();
    let before_ipc_bytes = serde_json::to_vec(&legacy_ipc_views).unwrap().len();
    let compact_views: Vec<DownloadTaskView<'_>> =
        after_tasks.iter().map(DownloadTaskView::from).collect();
    let after_ipc_bytes = serde_json::to_vec(&compact_views).unwrap().len();

    eprintln!(
        "[PHASE3_BENCH] mutations={total_mutations} tasks=80 | \
             lock_wait_us: before={b_lock_us} after={a_lock_us} | \
             disk_writes: before={b_writes} after={a_writes} | \
             full_serializations: before={b_ser} after={a_ser} | \
             ipc_bytes: before={before_ipc_bytes} after={after_ipc_bytes}"
    );

    assert_eq!(b_writes, total_mutations as u64);
    assert_eq!(b_ser, total_mutations as u64);
    assert_eq!(a_writes, 1);
    assert_eq!(a_ser, 1);
    assert!(
        after_ipc_bytes < before_ipc_bytes,
        "精简 IPC payload 应显著小于旧版全字段 payload ({after_ipc_bytes} vs {before_ipc_bytes})"
    );

    let _ = fs::remove_dir_all(&tmp);
}
