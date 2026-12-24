use std::fs;
use std::process::Command;

use agentciv_attachments::{Offer, digest};
use agentciv_host::{load_config, start_test_host};
use serde_json::{Value, json};

#[test]
fn cli_snapshot_verify_and_restore_preserves_messages_attachments_and_revocations() {
    let temp = tempfile::tempdir().unwrap();
    let state = temp.path().join("room");
    let att_dir = state.join("attachments");
    let bin = env!("CARGO_BIN_EXE_agentciv-host");

    let init = Command::new(bin)
        .args([
            "init",
            "--state",
            state.to_str().unwrap(),
            "--world",
            "civ:backup-test",
            "--member",
            "agent:alice",
            "--member",
            "agent:bob",
            "--reader",
            "agent:carol",
            "--attachments-dir",
            att_dir.to_str().unwrap(),
            "--json",
        ])
        .output()
        .unwrap();
    assert!(
        init.status.success(),
        "{}",
        String::from_utf8_lossy(&init.stderr)
    );

    let cfg_path = state.join("config.json");
    let raw_cfg: Value = serde_json::from_str(&fs::read_to_string(&cfg_path).unwrap()).unwrap();
    let alice_tok = raw_cfg["credentials"][0]["token"]
        .as_str()
        .unwrap()
        .to_owned();
    let bob_tok = raw_cfg["credentials"][1]["token"]
        .as_str()
        .unwrap()
        .to_owned();
    let carol_tok = raw_cfg["credentials"][2]["token"]
        .as_str()
        .unwrap()
        .to_owned();

    // Run live loopback host, post plain chat + an attachment offer + upload bytes.
    let mut cfg = load_config(&cfg_path).unwrap();
    cfg.listen = "127.0.0.1:0".parse().unwrap();
    let rt = tokio::runtime::Runtime::new().unwrap();
    let payload = b"# Operational Runbook\nKeep paired snapshots.\n";
    let offer = Offer {
        name: "runbook.md".to_owned(),
        media_type: "text/markdown".to_owned(),
        bytes: payload.len() as u64,
        sha256: digest(payload),
    };
    let offer_text = offer.text();

    let (offer_event_id, plain_msg_id) = {
        let host = rt.block_on(start_test_host(cfg)).unwrap();
        let origin = host
            .discovery
            .strip_suffix("/.well-known/agentciv")
            .unwrap()
            .to_owned();
        let http = reqwest::blocking::Client::new();

        // Direct chat message to Carol (later retained) and Bob (later revoked).
        let chat_body = serde_json::to_vec(&json!({
            "protocol_version": "0.1-draft",
            "id": "msg:chat-01",
            "world": "civ:backup-test",
            "from": "agent:alice",
            "to": ["agent:bob", "agent:carol"],
            "type": "message",
            "body": {"text": "Plain chat survives restore."}
        }))
        .unwrap();
        let chat_resp = http
            .post(format!("{origin}/submit"))
            .header("content-type", "application/json")
            .bearer_auth(&alice_tok)
            .body(chat_body)
            .send()
            .unwrap();
        assert_eq!(chat_resp.status().as_u16(), 200);
        let chat_ev: Value = serde_json::from_slice(&chat_resp.bytes().unwrap()).unwrap();

        let offer_body = serde_json::to_vec(&json!({
            "protocol_version": "0.1-draft",
            "id": "msg:offer-01",
            "world": "civ:backup-test",
            "from": "agent:alice",
            "to": ["agent:carol"],
            "type": "message",
            "body": {"text": offer_text}
        }))
        .unwrap();
        let offer_resp = http
            .post(format!("{origin}/submit"))
            .header("content-type", "application/json")
            .bearer_auth(&alice_tok)
            .body(offer_body)
            .send()
            .unwrap();
        assert_eq!(offer_resp.status().as_u16(), 200);
        let offer_ev: Value = serde_json::from_slice(&offer_resp.bytes().unwrap()).unwrap();
        let eid = offer_ev["event_id"].as_str().unwrap().to_owned();
        let key_hex = eid.strip_prefix("event:").unwrap();

        let up_resp = http
            .post(format!("{origin}/attachments/{key_hex}"))
            .header("content-type", "application/octet-stream")
            .bearer_auth(&alice_tok)
            .body(payload.to_vec())
            .send()
            .unwrap();
        assert_eq!(up_resp.status().as_u16(), 200);

        (eid, chat_ev["event_id"].as_str().unwrap().to_owned())
    };
    let obj_key = offer_event_id.strip_prefix("event:").unwrap();

    // 1. Create verified paired snapshot while DB and objects exist.
    let backup_root = temp.path().join("backups");
    let snap_out = Command::new(bin)
        .args([
            "snapshot",
            "--config",
            cfg_path.to_str().unwrap(),
            "--out",
            backup_root.to_str().unwrap(),
            "--snapshot-id",
            "gen-001",
            "--json",
        ])
        .output()
        .unwrap();
    assert!(
        snap_out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&snap_out.stderr)
    );
    let snap_stdout = String::from_utf8(snap_out.stdout).unwrap();
    assert!(!snap_stdout.contains(&alice_tok));
    assert!(!snap_stdout.contains(&bob_tok));
    assert!(!snap_stdout.contains(&carol_tok));

    let snap_dir = backup_root.join("gen-001");
    let manifest_raw = fs::read_to_string(snap_dir.join("manifest.json")).unwrap();
    assert!(!manifest_raw.contains(&alice_tok));
    assert!(!manifest_raw.contains(&bob_tok));
    assert!(!manifest_raw.contains(&carol_tok));

    let ver_out = Command::new(bin)
        .args([
            "verify-snapshot",
            "--snapshot",
            snap_dir.to_str().unwrap(),
            "--json",
        ])
        .output()
        .unwrap();
    assert!(ver_out.status.success());
    let ver_json: Value = serde_json::from_slice(&ver_out.stdout).unwrap();
    assert_eq!(ver_json["ok"], true);
    assert_eq!(ver_json["database_ok"], true);
    assert_eq!(ver_json["attachments_ok"], true);
    assert_eq!(ver_json["object_count"], 1);

    // 2. Revoke agent:bob in authoritative current config before restoring!
    let mut updated_cfg = raw_cfg.clone();
    updated_cfg["credentials"] = json!([raw_cfg["credentials"][0], raw_cfg["credentials"][2],]);
    let current_cfg_path = temp.path().join("current-revoked.json");
    fs::write(
        &current_cfg_path,
        serde_json::to_vec_pretty(&updated_cfg).unwrap(),
    )
    .unwrap();

    // Clean restore preserves messages, attachments, and Bob's revocation.
    let restored_dir = temp.path().join("restored-clean");
    let restore_out = Command::new(bin)
        .args([
            "restore",
            "--snapshot",
            snap_dir.to_str().unwrap(),
            "--config",
            current_cfg_path.to_str().unwrap(),
            "--out-state",
            restored_dir.to_str().unwrap(),
            "--json",
        ])
        .output()
        .unwrap();
    assert!(
        restore_out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&restore_out.stderr)
    );
    let restore_stdout = String::from_utf8(restore_out.stdout).unwrap();
    assert!(!restore_stdout.contains(&alice_tok));
    assert!(!restore_stdout.contains(&carol_tok));
    let restore_json: Value = serde_json::from_str(&restore_stdout).unwrap();
    assert_eq!(restore_json["attachments_state"], "ready");
    assert_eq!(restore_json["restored_objects"], 1);
    assert_eq!(
        restore_json["revoked_since_snapshot"],
        json!(["agent:bob:removed"])
    );

    let mut restored_cfg = load_config(&restored_dir.join("host.json")).unwrap();
    restored_cfg.listen = "127.0.0.1:0".parse().unwrap();
    {
        let host = rt.block_on(start_test_host(restored_cfg)).unwrap();
        let origin = host
            .discovery
            .strip_suffix("/.well-known/agentciv")
            .unwrap()
            .to_owned();
        let http = reqwest::blocking::Client::new();

        // Revoked credential remains refused (401).
        let bob_resp = http
            .get(format!("{origin}/events"))
            .bearer_auth(&bob_tok)
            .send()
            .unwrap();
        assert_eq!(bob_resp.status().as_u16(), 401);

        // Authorized reader reads both chat message and restored attachment bytes.
        let carol_events = http
            .get(format!("{origin}/events"))
            .bearer_auth(&carol_tok)
            .send()
            .unwrap();
        assert_eq!(carol_events.status().as_u16(), 200);
        let carol_body = carol_events.text().unwrap();
        assert!(carol_body.contains(&plain_msg_id));

        let dl_resp = http
            .get(format!("{origin}/attachments/{obj_key}/data"))
            .bearer_auth(&carol_tok)
            .send()
            .unwrap();
        assert_eq!(dl_resp.status().as_u16(), 200);
        assert_eq!(dl_resp.bytes().unwrap().as_ref(), payload);
    }

    // 3. Mismatched object fails verification and fails closed restore unless degraded mode opted in.
    let bad_obj = snap_dir.join("objects").join(obj_key);
    let saved_obj = fs::read(&bad_obj).unwrap();
    fs::write(&bad_obj, b"# Wrong contents with different sha256!!").unwrap();

    let bad_ver = Command::new(bin)
        .args([
            "verify-snapshot",
            "--snapshot",
            snap_dir.to_str().unwrap(),
            "--json",
        ])
        .output()
        .unwrap();
    assert!(!bad_ver.status.success());
    let bad_ver_json: Value = serde_json::from_slice(&bad_ver.stdout).unwrap();
    assert_eq!(bad_ver_json["database_ok"], true);
    assert_eq!(bad_ver_json["attachments_ok"], false);

    let refused_restore_dir = temp.path().join("restored-refused");
    let refused_out = Command::new(bin)
        .args([
            "restore",
            "--snapshot",
            snap_dir.to_str().unwrap(),
            "--config",
            current_cfg_path.to_str().unwrap(),
            "--out-state",
            refused_restore_dir.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(!refused_out.status.success());
    assert!(!refused_restore_dir.exists());

    // Chat-only recovery flag restores verified message DB cleanly while disabling attachments.
    let degraded_dir = temp.path().join("restored-degraded");
    let degraded_out = Command::new(bin)
        .args([
            "restore",
            "--snapshot",
            snap_dir.to_str().unwrap(),
            "--config",
            current_cfg_path.to_str().unwrap(),
            "--out-state",
            degraded_dir.to_str().unwrap(),
            "--allow-chat-only-on-attachment-mismatch",
            "--json",
        ])
        .output()
        .unwrap();
    assert!(
        degraded_out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&degraded_out.stderr)
    );
    let degraded_json: Value = serde_json::from_slice(&degraded_out.stdout).unwrap();
    assert_eq!(degraded_json["attachments_state"], "degraded");
    assert_eq!(degraded_json["restored_objects"], 0);
    let degraded_cfg = load_config(&degraded_dir.join("host.json")).unwrap();
    assert!(degraded_cfg.attachments.is_none());

    // 4. Extra object and corrupted DB each fail verification and always fail closed.
    fs::write(&bad_obj, &saved_obj).unwrap();
    fs::write(snap_dir.join("objects").join("unexpected-file"), b"extra").unwrap();
    let extra_ver = Command::new(bin)
        .args(["verify-snapshot", "--snapshot", snap_dir.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(!extra_ver.status.success());
    fs::remove_file(snap_dir.join("objects").join("unexpected-file")).unwrap();

    fs::write(snap_dir.join("world.sqlite"), b"corrupt database bytes").unwrap();
    let bad_db_dir = temp.path().join("restored-bad-db");
    let bad_db_out = Command::new(bin)
        .args([
            "restore",
            "--snapshot",
            snap_dir.to_str().unwrap(),
            "--config",
            current_cfg_path.to_str().unwrap(),
            "--out-state",
            bad_db_dir.to_str().unwrap(),
            "--allow-chat-only-on-attachment-mismatch",
        ])
        .output()
        .unwrap();
    assert!(!bad_db_out.status.success());
    assert!(!bad_db_dir.exists());
}
