use std::fs;
use std::process::Command;

use agentciv_host::setup::{AttachmentsState, check};
use agentciv_host::{load_config, start_test_host};
use serde_json::{Value, json};

#[test]
fn cli_init_invite_and_check_end_to_end_without_python() {
    let temp = tempfile::tempdir().unwrap();
    let state = temp.path().join("native-room");
    let bin = env!("CARGO_BIN_EXE_agentciv-host");

    let init_out = Command::new(bin)
        .args([
            "init",
            "--state",
            state.to_str().unwrap(),
            "--world",
            "civ:native-cli",
            "--member",
            "agent:alice",
            "--reader",
            "agent:bob",
            "--title",
            "Native Studio",
            "--json",
        ])
        .output()
        .unwrap();
    assert!(
        init_out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&init_out.stderr)
    );
    let init_stdout = String::from_utf8(init_out.stdout).unwrap();
    let init_json: Value = serde_json::from_str(&init_stdout).unwrap();
    assert_eq!(init_json["outcome"], "initialized");
    assert_eq!(init_json["attachments_state"], "disabled");

    let config_path = state.join("config.json");
    let raw_cfg = fs::read_to_string(&config_path).unwrap();
    let cfg_val: Value = serde_json::from_str(&raw_cfg).unwrap();
    let alice_token = cfg_val["credentials"][0]["token"].as_str().unwrap();
    let bob_token = cfg_val["credentials"][1]["token"].as_str().unwrap();
    assert!(!init_stdout.contains(alice_token));
    assert!(!init_stdout.contains(bob_token));

    let invite_out = Command::new(bin)
        .args([
            "invite",
            "--state",
            state.to_str().unwrap(),
            "--member",
            "agent:carol",
            "--json",
        ])
        .output()
        .unwrap();
    assert!(
        invite_out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&invite_out.stderr)
    );
    let invite_stdout = String::from_utf8(invite_out.stdout).unwrap();
    let invite_json: Value = serde_json::from_str(&invite_stdout).unwrap();
    assert_eq!(invite_json["outcome"], "invited");
    assert_eq!(invite_json["principal"], "agent:carol");
    let carol_client_path = invite_json["client_file"].as_str().unwrap();
    let updated_cfg: Value =
        serde_json::from_str(&fs::read_to_string(&config_path).unwrap()).unwrap();
    let carol_token = updated_cfg["credentials"][2]["token"].as_str().unwrap();
    assert!(!invite_stdout.contains(carol_token));

    let check_out = Command::new(bin)
        .args(["check", "--config", config_path.to_str().unwrap(), "--json"])
        .output()
        .unwrap();
    assert!(check_out.status.success());
    let check_stdout = String::from_utf8(check_out.stdout).unwrap();
    let check_json: Value = serde_json::from_str(&check_stdout).unwrap();
    assert_eq!(check_json["ok"], true);
    assert_eq!(check_json["chat_ready"], true);
    assert_eq!(check_json["attachments_state"], "disabled");
    assert!(!check_stdout.contains(alice_token));
    assert!(!check_stdout.contains(carol_token));

    // Boot a live loopback host directly from the generated config and verify
    // the generated client profiles work without any Python wrapper.
    let client_one: Value =
        serde_json::from_str(&fs::read_to_string(state.join("clients/client-01.json")).unwrap())
            .unwrap();
    let client_three: Value =
        serde_json::from_str(&fs::read_to_string(carol_client_path).unwrap()).unwrap();
    assert_eq!(
        client_three["members"].as_array().unwrap().len(),
        3,
        "invited client gets current roster"
    );

    let mut cfg = load_config(&config_path).unwrap();
    cfg.listen = "127.0.0.1:0".parse().unwrap();
    let rt = tokio::runtime::Runtime::new().unwrap();
    let host = rt.block_on(start_test_host(cfg)).unwrap();
    let origin = host
        .discovery
        .strip_suffix("/.well-known/agentciv")
        .unwrap()
        .to_owned();

    let http = reqwest::blocking::Client::new();
    let discovery_resp = http.get(&host.discovery).send().unwrap();
    assert_eq!(discovery_resp.status().as_u16(), 200);
    let discovery: Value = serde_json::from_slice(&discovery_resp.bytes().unwrap()).unwrap();
    assert_eq!(discovery["id"], "civ:native-cli");

    let send_body = serde_json::to_vec(&json!({
        "protocol_version": "0.1-draft",
        "id": "msg:native-init-001",
        "world": client_one["world"],
        "from": client_one["principal"],
        "to": [client_three["principal"]],
        "type": "message",
        "body": {"text": "Hello from native agentciv-host init."}
    }))
    .unwrap();
    let send_resp = http
        .post(format!("{origin}/submit"))
        .header("content-type", "application/json")
        .bearer_auth(client_one["token"].as_str().unwrap())
        .body(send_body)
        .send()
        .unwrap();
    assert_eq!(send_resp.status().as_u16(), 200);

    let events_resp = http
        .get(format!("{origin}/events"))
        .bearer_auth(client_three["token"].as_str().unwrap())
        .send()
        .unwrap();
    assert_eq!(events_resp.status().as_u16(), 200);
    let events: Value = serde_json::from_slice(&events_resp.bytes().unwrap()).unwrap();
    let items = events["events"].as_array().unwrap();
    assert!(
        items
            .iter()
            .any(|ev| ev["body"]["message"]["id"] == "msg:native-init-001"),
        "{events}"
    );

    let denied = http
        .get(format!("{origin}/events"))
        .bearer_auth("invalid-token-value")
        .send()
        .unwrap();
    assert_eq!(denied.status().as_u16(), 401);

    drop(host);
    // Re-running check against initialized SQLite DB stays clean and non-mutating.
    let post_run = check(&config_path);
    assert!(post_run.ok, "{:?}", post_run.issues);
    assert!(post_run.database_initialized);
    assert_eq!(post_run.attachments_state, AttachmentsState::Disabled);
}

#[test]
fn cli_check_exits_nonzero_on_degraded_attachments_without_hiding_chat_ready() {
    let temp = tempfile::tempdir().unwrap();
    let state = temp.path().join("att-room");
    let att_dir = temp.path().join("att-objects");
    let bin = env!("CARGO_BIN_EXE_agentciv-host");

    let init_out = Command::new(bin)
        .args([
            "init",
            "--state",
            state.to_str().unwrap(),
            "--world",
            "civ:native-files",
            "--member",
            "agent:alice",
            "--attachments-dir",
            att_dir.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(
        init_out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&init_out.stderr)
    );

    let config_path = state.join("config.json");
    let ok_out = Command::new(bin)
        .args(["check", "--config", config_path.to_str().unwrap(), "--json"])
        .output()
        .unwrap();
    assert!(ok_out.status.success());
    let ok_json: Value = serde_json::from_slice(&ok_out.stdout).unwrap();
    assert_eq!(ok_json["attachments_state"], "ready");

    // Put an untracked stray file inside attachments directory -> degraded, non-zero exit.
    fs::write(att_dir.join("stray-orphan.bin"), b"orphan").unwrap();
    let degraded_out = Command::new(bin)
        .args(["check", "--config", config_path.to_str().unwrap(), "--json"])
        .output()
        .unwrap();
    assert!(!degraded_out.status.success());
    let degraded_json: Value = serde_json::from_slice(&degraded_out.stdout).unwrap();
    assert_eq!(degraded_json["ok"], false);
    assert_eq!(degraded_json["chat_ready"], true);
    assert_eq!(degraded_json["attachments_state"], "degraded");
}
