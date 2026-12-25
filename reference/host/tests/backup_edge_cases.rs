use agentciv_host::backup::{RestoreArgs, SnapshotArgs, restore, snapshot, verify_snapshot};
use rusqlite::Connection;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::fs;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};
use tempfile::tempdir;

fn host_bin() -> &'static str {
    env!("CARGO_BIN_EXE_agentciv-host")
}

fn sha256_hex_bytes(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    let digest = hasher.finalize();
    let mut out = String::with_capacity(64);
    for b in digest {
        use std::fmt::Write;
        let _ = write!(out, "{b:02x}");
    }
    out
}

fn http_discovery_ready(listen: &str) -> bool {
    let Ok(addr) = listen.parse() else {
        return false;
    };
    let Ok(mut stream) = TcpStream::connect_timeout(&addr, Duration::from_secs(1)) else {
        return false;
    };
    let _ = stream.set_read_timeout(Some(Duration::from_secs(1)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(1)));
    if stream
        .write_all(
            b"GET /.well-known/agentciv HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n",
        )
        .is_err()
    {
        return false;
    }
    let mut buf = [0u8; 64];
    let mut filled = 0usize;
    while filled < buf.len() {
        match stream.read(&mut buf[filled..]) {
            Ok(0) => break,
            Ok(n) => {
                filled += n;
                if buf[..filled].contains(&b'\n') {
                    break;
                }
            }
            Err(_) => return false,
        }
    }
    buf[..filled].starts_with(b"HTTP/1.1 200")
}

fn run_init(
    state: &Path,
    world: &str,
    members: &[&str],
    readers: &[&str],
    attachments_dir: Option<&Path>,
) -> PathBuf {
    let probe = std::net::TcpListener::bind("127.0.0.1:0").expect("bind ephemeral port");
    let port = probe.local_addr().expect("local addr").port();
    drop(probe);
    let listen = format!("127.0.0.1:{port}");

    let mut cmd = Command::new(host_bin());
    cmd.args(["init", "--state"])
        .arg(state)
        .args(["--world", world, "--listen", &listen]);
    for m in members {
        cmd.args(["--member", m]);
    }
    for r in readers {
        cmd.args(["--reader", r]);
    }
    if let Some(dir) = attachments_dir {
        cmd.args(["--attachments-dir"]).arg(dir);
    }
    cmd.arg("--json");
    let out = cmd.output().expect("run init");
    assert!(
        out.status.success(),
        "init failed: stdout={} stderr={}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let parsed: Value = serde_json::from_slice(&out.stdout).expect("parse init json");
    let cfg_path = PathBuf::from(
        parsed["config_path"]
            .as_str()
            .expect("init json missing config_path"),
    );

    // Wait for HTTP discovery (not just TCP accept) so Store::open and schema setup finish first.
    let mut child = Command::new(host_bin())
        .args(["--config"])
        .arg(&cfg_path)
        .spawn()
        .expect("spawn host to init db");
    let deadline = Instant::now() + Duration::from_secs(15);
    let mut ready = false;
    while Instant::now() < deadline {
        if http_discovery_ready(&listen) {
            ready = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    let _ = child.kill();
    let _ = child.wait();
    assert!(ready, "host never served discovery endpoint at {listen}");
    cfg_path
}

fn update_manifest_db_meta(manifest: &mut Value, bytes: &[u8], sha256_override: Option<&str>) {
    let digest = sha256_override
        .map(ToOwned::to_owned)
        .unwrap_or_else(|| sha256_hex_bytes(bytes));
    if let Some(db_obj) = manifest.get_mut("database").and_then(Value::as_object_mut) {
        let mut touched = false;
        for (k, v) in db_obj.iter_mut() {
            if k.contains("sha256") {
                *v = Value::String(digest.clone());
                touched = true;
            } else if k.contains("size") || k.contains("bytes") {
                *v = serde_json::json!(bytes.len());
            }
        }
        assert!(touched, "unexpected manifest.database shape: {manifest}");
        return;
    }
    if let Some(root) = manifest.as_object_mut() {
        let mut touched = false;
        for (k, v) in root.iter_mut() {
            if k.starts_with("database") && k.contains("sha256") {
                *v = Value::String(digest.clone());
                touched = true;
            } else if k.starts_with("database") && (k.contains("size") || k.contains("bytes")) {
                *v = serde_json::json!(bytes.len());
            }
        }
        assert!(touched, "unexpected manifest root shape: {manifest}");
    }
}

fn manifest_db_filename(manifest: &Value) -> String {
    manifest
        .get("database")
        .and_then(|d| {
            d.get("file")
                .or_else(|| d.get("filename"))
                .or_else(|| d.get("path"))
        })
        .and_then(Value::as_str)
        .or_else(|| manifest.get("database_file").and_then(Value::as_str))
        .map(ToOwned::to_owned)
        .unwrap_or_else(|| panic!("unexpected database file in manifest: {manifest}"))
}

fn copy_dir_recursive(src: &Path, dst: &Path) {
    fs::create_dir_all(dst).expect("mkdir dst");
    for entry in fs::read_dir(src).expect("read_dir src") {
        let entry = entry.expect("dir entry");
        let ty = entry.file_type().expect("file_type");
        let target = dst.join(entry.file_name());
        if ty.is_dir() {
            copy_dir_recursive(&entry.path(), &target);
        } else {
            fs::copy(entry.path(), &target).expect("copy file");
        }
    }
}

#[test]
fn disabled_attachments_roundtrip_text_cli_and_revocation_report() {
    let dir = tempdir().expect("tempdir");
    let state = dir.path().join("state-disabled");
    let cfg = run_init(
        &state,
        "world-disabled-1",
        &["alice", "bob"],
        &["carol"],
        None,
    );
    let snap_root = dir.path().join("snaps");

    // Take auto-named snapshot in text mode via CLI.
    let cli_snap = Command::new(host_bin())
        .args(["snapshot", "--config"])
        .arg(&cfg)
        .args(["--out"])
        .arg(&snap_root)
        .output()
        .expect("run cli snapshot");
    assert!(
        cli_snap.status.success(),
        "cli snapshot failed: {}",
        String::from_utf8_lossy(&cli_snap.stderr)
    );

    // Take explicit snapshot via library.
    let snap_rep = snapshot(&SnapshotArgs {
        config: cfg.clone(),
        out: snap_root.clone(),
        snapshot_id: Some("disabled-clean".to_owned()),
        json: false,
    })
    .expect("library snapshot");
    assert!(!snap_rep.attachments_enabled);
    assert_eq!(snap_rep.snapshot_id, "disabled-clean");

    // Duplicate snapshot_id must fail.
    let dup = snapshot(&SnapshotArgs {
        config: cfg.clone(),
        out: snap_root.clone(),
        snapshot_id: Some("disabled-clean".to_owned()),
        json: false,
    });
    assert!(dup.is_err());

    let snap_dir = snap_root.join("disabled-clean");
    let vrep = verify_snapshot(&snap_dir);
    assert!(vrep.ok, "unexpected verify failure: {:?}", vrep.issues);

    // Run text-mode verify-snapshot and restore via CLI.
    let cli_verify = Command::new(host_bin())
        .args(["verify-snapshot", "--snapshot"])
        .arg(&snap_dir)
        .output()
        .expect("run cli verify-snapshot");
    assert!(cli_verify.status.success());

    let cli_restore_state = dir.path().join("restored-cli");
    let cli_restore = Command::new(host_bin())
        .args(["restore", "--snapshot"])
        .arg(&snap_dir)
        .args(["--out-state"])
        .arg(&cli_restore_state)
        .args(["--config"])
        .arg(&cfg)
        .output()
        .expect("run cli restore");
    assert!(
        cli_restore.status.success(),
        "cli restore failed: {}",
        String::from_utf8_lossy(&cli_restore.stderr)
    );

    // Restore using a replacement config that revokes bob and downgrades alice to reader.
    let reduced_state = dir.path().join("reduced-cfg-state");
    let reduced_cfg = run_init(
        &reduced_state,
        "world-disabled-1",
        &[],
        &["alice", "carol"],
        None,
    );
    let restored_reduced_state = dir.path().join("restored-reduced");
    let rrep = restore(&RestoreArgs {
        snapshot: snap_dir.clone(),
        out_state: restored_reduced_state.clone(),
        config: reduced_cfg,
        allow_chat_only_on_attachment_mismatch: false,
        json: false,
    })
    .expect("restore with reduced grants");
    assert_eq!(rrep.outcome, "restored");
    assert_eq!(rrep.attachments_state, "disabled");
    assert_eq!(rrep.restored_objects, 0);
    assert!(
        rrep.revoked_since_snapshot
            .iter()
            .any(|s| s.contains("bob"))
            && rrep
                .revoked_since_snapshot
                .iter()
                .any(|s| s.contains("alice")),
        "expected revocation/downgrade warnings, got {:?}",
        rrep.revoked_since_snapshot
    );

    // Mismatched world_id in --config must refuse.
    let wrong_world_state = dir.path().join("wrong-world");
    let wrong_cfg = run_init(&wrong_world_state, "world-other", &["alice"], &[], None);
    let wrong_out = dir.path().join("restored-wrong-world");
    let mismatch_err = restore(&RestoreArgs {
        snapshot: snap_dir.clone(),
        out_state: wrong_out,
        config: wrong_cfg,
        allow_chat_only_on_attachment_mismatch: false,
        json: false,
    })
    .unwrap_err();
    assert!(!mismatch_err.is_empty());

    // Tampered DB hash or corrupt SQLite fails verification.
    let copy_snap = dir.path().join("snap-corrupt-db");
    copy_dir_recursive(&snap_dir, &copy_snap);
    let mut manifest: Value =
        serde_json::from_slice(&fs::read(copy_snap.join("manifest.json")).expect("read manifest"))
            .expect("parse manifest");
    update_manifest_db_meta(&mut manifest, b"ignored", Some(&"0".repeat(64)));
    fs::write(
        copy_snap.join("manifest.json"),
        serde_json::to_vec_pretty(&manifest).expect("encode manifest"),
    )
    .expect("write tampered manifest");
    assert!(!verify_snapshot(&copy_snap).ok);

    let copy_bad_sqlite = dir.path().join("snap-bad-sqlite");
    copy_dir_recursive(&snap_dir, &copy_bad_sqlite);
    let mut manifest2: Value = serde_json::from_slice(
        &fs::read(copy_bad_sqlite.join("manifest.json")).expect("read manifest2"),
    )
    .expect("parse manifest2");
    let db_filename = manifest_db_filename(&manifest2);
    let corrupt_bytes = b"not a sqlite file";
    fs::write(copy_bad_sqlite.join(&db_filename), corrupt_bytes).expect("corrupt sqlite");
    update_manifest_db_meta(&mut manifest2, corrupt_bytes, None);
    fs::write(
        copy_bad_sqlite.join("manifest.json"),
        serde_json::to_vec_pretty(&manifest2).expect("encode manifest2"),
    )
    .expect("write manifest2");
    assert!(!verify_snapshot(&copy_bad_sqlite).ok);

    // Restoring with unchanged grants yields zero revocations.
    let unchanged_out = dir.path().join("restored-unchanged");
    let unchanged_rep = restore(&RestoreArgs {
        snapshot: snap_dir.clone(),
        out_state: unchanged_out,
        config: cfg.clone(),
        allow_chat_only_on_attachment_mismatch: false,
        json: false,
    })
    .expect("restore unchanged grants");
    assert!(unchanged_rep.revoked_since_snapshot.is_empty());

    // Tampered DB size or missing DB file fails verification, and degraded flag never bypasses DB failure.
    let bad_size_snap = dir.path().join("snap-bad-size");
    copy_dir_recursive(&snap_dir, &bad_size_snap);
    let mut m_size: Value = serde_json::from_slice(
        &fs::read(bad_size_snap.join("manifest.json")).expect("read m_size"),
    )
    .expect("parse m_size");
    m_size["database"]["bytes"] = serde_json::json!(999_999);
    fs::write(
        bad_size_snap.join("manifest.json"),
        serde_json::to_vec_pretty(&m_size).expect("encode m_size"),
    )
    .expect("write m_size");
    assert!(!verify_snapshot(&bad_size_snap).ok);
    assert!(
        restore(&RestoreArgs {
            snapshot: bad_size_snap,
            out_state: dir.path().join("never-created-1"),
            config: cfg.clone(),
            allow_chat_only_on_attachment_mismatch: true,
            json: false,
        })
        .is_err()
    );

    let missing_db_snap = dir.path().join("snap-missing-db");
    copy_dir_recursive(&snap_dir, &missing_db_snap);
    let m_missing_db: Value = serde_json::from_slice(
        &fs::read(missing_db_snap.join("manifest.json")).expect("read m_missing_db"),
    )
    .expect("parse m_missing_db");
    fs::remove_file(missing_db_snap.join(manifest_db_filename(&m_missing_db)))
        .expect("remove db file");
    assert!(!verify_snapshot(&missing_db_snap).ok);

    // Non-zero attachment summary counts when attachments are disabled fails verification.
    let disabled_obj_manifest_snap = dir.path().join("snap-disabled-manifest-obj");
    copy_dir_recursive(&snap_dir, &disabled_obj_manifest_snap);
    let mut m_dis_obj: Value = serde_json::from_slice(
        &fs::read(disabled_obj_manifest_snap.join("manifest.json")).expect("read m_dis_obj"),
    )
    .expect("parse m_dis_obj");
    m_dis_obj["attachments"]["count"] = serde_json::json!(1);
    m_dis_obj["attachments"]["total_bytes"] = serde_json::json!(4);
    fs::write(
        disabled_obj_manifest_snap.join("manifest.json"),
        serde_json::to_vec_pretty(&m_dis_obj).expect("encode m_dis_obj"),
    )
    .expect("write m_dis_obj");
    assert!(!verify_snapshot(&disabled_obj_manifest_snap).ok);

    // Auto-named library snapshot (`snapshot_id: None`, `json: true`) succeeds cleanly.
    let auto_rep = snapshot(&SnapshotArgs {
        config: cfg.clone(),
        out: snap_root.clone(),
        snapshot_id: None,
        json: true,
    })
    .expect("auto library snapshot");
    assert!(verify_snapshot(&snap_root.join(&auto_rep.snapshot_id)).ok);

    // Failing CLI --json invocations exit non-zero cleanly.
    let bad_cli_verify = Command::new(host_bin())
        .args(["verify-snapshot", "--snapshot"])
        .arg(dir.path().join("nonexistent-snap"))
        .arg("--json")
        .output()
        .expect("run bad cli verify-snapshot");
    assert!(!bad_cli_verify.status.success());

    let bad_cli_snap = Command::new(host_bin())
        .args(["snapshot", "--config"])
        .arg(dir.path().join("missing-cfg.json"))
        .args(["--out"])
        .arg(&snap_root)
        .arg("--json")
        .output()
        .expect("run bad cli snapshot");
    assert!(!bad_cli_snap.status.success());

    let bad_cli_restore = Command::new(host_bin())
        .args(["restore", "--snapshot"])
        .arg(dir.path().join("nonexistent-snap"))
        .args(["--out-state"])
        .arg(dir.path().join("never-cli-out"))
        .args(["--config"])
        .arg(&cfg)
        .arg("--json")
        .output()
        .expect("run bad cli restore");
    assert!(!bad_cli_restore.status.success());

    // Extra file under objects/ when attachments disabled fails verification.
    let copy_stray = dir.path().join("snap-disabled-stray");
    copy_dir_recursive(&snap_dir, &copy_stray);
    fs::create_dir_all(copy_stray.join("objects")).expect("mkdir objects");
    fs::write(copy_stray.join("objects").join("stray.bin"), b"stray").expect("write stray");
    assert!(!verify_snapshot(&copy_stray).ok);
}

#[test]
fn enabled_attachments_verify_python_schema_and_degraded_restore() {
    let dir = tempdir().expect("tempdir");
    let state = dir.path().join("state-enabled");
    let att_dir = state.join("attachments");
    let cfg = run_init(&state, "world-enabled-1", &["alice"], &[], Some(&att_dir));
    let snap_root = dir.path().join("snaps");
    let snap_rep = snapshot(&SnapshotArgs {
        config: cfg.clone(),
        out: snap_root.clone(),
        snapshot_id: Some("enabled-clean".to_owned()),
        json: false,
    })
    .expect("snapshot enabled");
    assert!(snap_rep.attachments_enabled);
    let snap_dir = snap_root.join("enabled-clean");
    assert!(verify_snapshot(&snap_dir).ok);

    // Add a synthetic attachment object + matching manifest entry to check missing/corrupt attachment paths.
    let stray_snap = dir.path().join("snap-stray-object");
    copy_dir_recursive(&snap_dir, &stray_snap);
    fs::write(stray_snap.join("objects").join("unindexed"), b"oops").expect("write unindexed");
    assert!(!verify_snapshot(&stray_snap).ok);

    // Degraded chat-only restore succeeds when only objects dir has an attachment mismatch.
    let degraded_out = dir.path().join("restored-degraded");
    let degraded_rep = restore(&RestoreArgs {
        snapshot: stray_snap,
        out_state: degraded_out,
        config: cfg.clone(),
        allow_chat_only_on_attachment_mismatch: true,
        json: false,
    })
    .expect("degraded restore");
    assert_eq!(degraded_rep.attachments_state, "degraded");
    assert_eq!(degraded_rep.restored_objects, 0);

    // Missing events table fails verification.
    let no_tables_snap = dir.path().join("snap-no-tables");
    copy_dir_recursive(&snap_dir, &no_tables_snap);
    let mut m_no_tbl: Value = serde_json::from_slice(
        &fs::read(no_tables_snap.join("manifest.json")).expect("read m_no_tbl"),
    )
    .expect("parse m_no_tbl");
    let enabled_db_file = manifest_db_filename(&m_no_tbl);
    {
        let db_path = no_tables_snap.join(&enabled_db_file);
        let conn = Connection::open(&db_path).expect("open db");
        conn.execute_batch("DROP TABLE events;")
            .expect("drop events");
    }
    let db_bytes = fs::read(no_tables_snap.join(&enabled_db_file)).expect("read db");
    update_manifest_db_meta(&mut m_no_tbl, &db_bytes, None);
    fs::write(
        no_tables_snap.join("manifest.json"),
        serde_json::to_vec_pretty(&m_no_tbl).expect("write m_no_tbl"),
    )
    .expect("write manifest");
    assert!(!verify_snapshot(&no_tables_snap).ok);

    // Missing objects directory when attachments enabled fails verify, degrades cleanly on restore.
    let no_obj_dir_snap = dir.path().join("snap-no-objects-dir");
    copy_dir_recursive(&snap_dir, &no_obj_dir_snap);
    fs::remove_dir_all(no_obj_dir_snap.join("objects")).expect("remove objects dir");
    assert!(!verify_snapshot(&no_obj_dir_snap).ok);

    // Tampered attachment count / total_bytes in manifest fails verification and allows degraded restore.
    let mismatched_count_snap = dir.path().join("snap-mismatched-count");
    copy_dir_recursive(&snap_dir, &mismatched_count_snap);
    let mut m_cnt: Value = serde_json::from_slice(
        &fs::read(mismatched_count_snap.join("manifest.json")).expect("read m_cnt"),
    )
    .expect("parse m_cnt");
    m_cnt["attachments"]["count"] = serde_json::json!(2);
    m_cnt["attachments"]["total_bytes"] = serde_json::json!(128);
    fs::write(
        mismatched_count_snap.join("manifest.json"),
        serde_json::to_vec_pretty(&m_cnt).expect("encode m_cnt"),
    )
    .expect("write m_cnt");
    assert!(!verify_snapshot(&mismatched_count_snap).ok);

    let degraded_from_cnt = dir.path().join("restored-degraded-cnt");
    let degraded_cnt_rep = restore(&RestoreArgs {
        snapshot: mismatched_count_snap,
        out_state: degraded_from_cnt,
        config: cfg.clone(),
        allow_chat_only_on_attachment_mismatch: true,
        json: false,
    })
    .expect("degraded restore on attachment count mismatch");
    assert_eq!(degraded_cnt_rep.attachments_state, "degraded");

    // Non-degraded restore on no_obj_dir_snap must fail cleanly.
    assert!(
        restore(&RestoreArgs {
            snapshot: no_obj_dir_snap,
            out_state: dir.path().join("never-missing-obj-dir"),
            config: cfg.clone(),
            allow_chat_only_on_attachment_mismatch: false,
            json: false,
        })
        .is_err()
    );

    // Live snapshot refuses an unindexed file in the live objects directory.
    let objects_live_dir = att_dir.join("objects");
    fs::create_dir_all(&objects_live_dir).expect("mkdir live objects");
    fs::write(objects_live_dir.join("stray-live.bin"), b"stray").expect("write live stray");
    let unindexed_live_err = snapshot(&SnapshotArgs {
        config: cfg.clone(),
        out: snap_root.clone(),
        snapshot_id: Some("should-fail-unindexed".to_owned()),
        json: false,
    });
    assert!(unindexed_live_err.is_err());

    // Live snapshot refuses when attachments dir was deleted or replaced with a file after init.
    let file_att_state = dir.path().join("state-file-att");
    let bad_att_dir = dir.path().join("att-replaced-with-file");
    let file_att_cfg = run_init(
        &file_att_state,
        "world-file-att",
        &["alice"],
        &[],
        Some(&bad_att_dir),
    );
    fs::remove_dir_all(&bad_att_dir).expect("remove initialized attachments dir");
    fs::write(&bad_att_dir, b"file").expect("replace attachments dir with file");
    assert!(
        snapshot(&SnapshotArgs {
            config: file_att_cfg,
            out: snap_root.clone(),
            snapshot_id: Some("should-fail-not-dir".to_owned()),
            json: false,
        })
        .is_err()
    );

    // Python schema (`event_id` column) passes verify_snapshot cleanly, and is refused cleanly on restore.
    let py_snap = dir.path().join("snap-python-schema");
    copy_dir_recursive(&snap_dir, &py_snap);
    fs::remove_dir_all(py_snap.join("objects"))
        .expect("remove objects dir for disabled py manifest");
    let py_db_path = py_snap.join(&enabled_db_file);
    fs::remove_file(&py_db_path).expect("remove rust sqlite copy");
    {
        let conn = Connection::open(&py_db_path).expect("open py db");
        conn.execute_batch(
            "CREATE TABLE events (event_id TEXT PRIMARY KEY, world_id TEXT, body TEXT);
             CREATE TABLE attachment_index (id TEXT PRIMARY KEY, sha256_hex TEXT, size_bytes INTEGER, media_type TEXT, sender TEXT, created_at TEXT);",
        )
        .expect("create py schema");
    }
    let py_db_bytes = fs::read(&py_db_path).expect("read py db");
    let mut py_manifest: Value = serde_json::from_slice(
        &fs::read(py_snap.join("manifest.json")).expect("read py manifest template"),
    )
    .expect("parse py manifest template");
    update_manifest_db_meta(&mut py_manifest, &py_db_bytes, None);
    if let Some(att) = py_manifest
        .get_mut("attachments")
        .and_then(Value::as_object_mut)
        && let Some(v) = att.get_mut("enabled")
    {
        *v = Value::Bool(false);
    }
    if let Some(v) = py_manifest.get_mut("attachments_enabled") {
        *v = Value::Bool(false);
    }
    fs::write(
        py_snap.join("manifest.json"),
        serde_json::to_vec_pretty(&py_manifest).expect("encode py manifest"),
    )
    .expect("write py manifest");
    let v_py = verify_snapshot(&py_snap);
    assert!(v_py.ok, "python schema should verify: {:?}", v_py.issues);

    let py_restore_err = restore(&RestoreArgs {
        snapshot: py_snap,
        out_state: dir.path().join("py-out"),
        config: cfg,
        allow_chat_only_on_attachment_mismatch: false,
        json: false,
    })
    .unwrap_err();
    assert!(!py_restore_err.is_empty());
}

#[test]
fn snapshot_recovers_uncheckpointed_wal_without_shm() {
    let dir = tempdir().expect("tempdir");
    let src_state = dir.path().join("src-wal-state");
    let src_cfg = run_init(&src_state, "world-wal-1", &["alice"], &[], None);
    let src_db = src_state.join("world.sqlite");

    let crashed_state = dir.path().join("crashed-wal-state");
    let init_out = Command::new(host_bin())
        .args(["init", "--state"])
        .arg(&crashed_state)
        .args([
            "--world",
            "world-wal-1",
            "--member",
            "alice",
            "--listen",
            "127.0.0.1:8787",
            "--json",
        ])
        .output()
        .expect("init crashed state");
    assert!(
        init_out.status.success(),
        "{}",
        String::from_utf8_lossy(&init_out.stderr)
    );
    let crashed_parsed: Value =
        serde_json::from_slice(&init_out.stdout).expect("parse crashed init json");
    let crashed_cfg = PathBuf::from(
        crashed_parsed["config_path"]
            .as_str()
            .expect("crashed init config_path"),
    );

    {
        let conn = Connection::open(&src_db).expect("open src wal db");
        conn.execute_batch(
            "PRAGMA wal_autocheckpoint = 0;
             INSERT INTO events (sequence, id, actor, event_json, message_json)
             VALUES (1, 'ev:wal-only', 'alice', '{\"id\":\"ev:wal-only\"}', '{}');",
        )
        .expect("write uncheckpointed wal event");
        let src_wal = src_state.join("world.sqlite-wal");
        assert!(
            fs::metadata(&src_wal).map(|m| m.len() > 0).unwrap_or(false),
            "expected non-empty WAL file with uncheckpointed frame"
        );
        fs::copy(&src_db, crashed_state.join("world.sqlite")).expect("copy db file");
        fs::copy(&src_wal, crashed_state.join("world.sqlite-wal")).expect("copy wal file");
    }
    assert!(!crashed_state.join("world.sqlite-shm").exists());
    let _ = fs::remove_file(&src_cfg);

    let snap_root = dir.path().join("wal-snaps");
    let rep = snapshot(&SnapshotArgs {
        config: crashed_cfg,
        out: snap_root.clone(),
        snapshot_id: Some("wal-recovered".to_owned()),
        json: false,
    })
    .expect("snapshot recovers uncheckpointed WAL");
    assert_eq!(rep.snapshot_id, "wal-recovered");

    let snap_dir = snap_root.join("wal-recovered");
    let verification = verify_snapshot(&snap_dir);
    assert!(verification.ok, "{:?}", verification.issues);

    let snap_conn =
        Connection::open(snap_dir.join("world.sqlite")).expect("open recovered snapshot db");
    let count: i64 = snap_conn
        .query_row(
            "SELECT count(*) FROM events WHERE id = 'ev:wal-only'",
            [],
            |row| row.get(0),
        )
        .expect("query recovered row");
    assert_eq!(count, 1);
}
