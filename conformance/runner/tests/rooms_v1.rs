use std::env;
use std::fs;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};

use agentciv_conformance::{CaseStatus, ROOMS_CASES, run_extended_with_peer, run_rooms};
use reqwest::blocking::Client;
use serde_json::{Value, json};

static TEMP_SEQ: AtomicU64 = AtomicU64::new(1);

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(prefix: &str) -> Self {
        let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let path = env::temp_dir().join(format!(
            "agentciv-conformance-{prefix}-{}-{seq}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).expect("create conformance temp dir");
        Self { path }
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

struct RunningHost {
    child: Child,
    discovery_url: String,
    origin: String,
}

impl Drop for RunningHost {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("workspace root")
}

fn host_exe_name() -> &'static str {
    if cfg!(windows) {
        "agentciv-host.exe"
    } else {
        "agentciv-host"
    }
}

fn find_rust_host() -> PathBuf {
    let exe = host_exe_name();
    let mut candidates = Vec::new();
    if let Ok(current) = env::current_exe()
        && let Some(dir) = current.parent()
    {
        candidates.push(dir.join(exe));
        if let Some(parent) = dir.parent() {
            candidates.push(parent.join(exe));
        }
    }
    if let Some(target_dir) = env::var_os("CARGO_TARGET_DIR") {
        let target_root = PathBuf::from(target_dir);
        candidates.push(target_root.join("debug").join(exe));
        candidates.push(target_root.join("release").join(exe));
    }
    let root = workspace_root();
    candidates.push(root.join("target").join("debug").join(exe));
    candidates.push(root.join("target").join("release").join(exe));
    let isolated_target = root.join("target").join("conformance-host-bin");
    candidates.push(isolated_target.join("debug").join(exe));

    if let Some(found) = candidates.into_iter().find(|path| path.is_file()) {
        return found;
    }

    let mut build = Command::new("cargo");
    build
        .current_dir(&root)
        .env_remove("CARGO_TARGET_DIR")
        .env("CARGO_BUILD_JOBS", "1")
        .args([
            "build",
            "-p",
            "agentciv-host",
            "--bin",
            "agentciv-host",
            "--locked",
            "--target-dir",
        ])
        .arg(&isolated_target);
    let status = build.status().expect("build agentciv-host binary");
    assert!(status.success(), "cargo build agentciv-host failed");
    let built = isolated_target.join("debug").join(exe);
    assert!(built.is_file(), "built agentciv-host binary missing");
    built
}

fn find_python(root: &Path) -> String {
    for candidate in [
        root.join(".venv").join("Scripts").join("python.exe"),
        root.join(".venv").join("bin").join("python"),
    ] {
        if candidate.is_file() {
            return candidate.to_string_lossy().into_owned();
        }
    }
    for program in ["python3", "python"] {
        if let Ok(output) = Command::new(program).arg("--version").output()
            && output.status.success()
        {
            return program.to_owned();
        }
    }
    panic!("no Python interpreter found for conformance host tests");
}

fn write_host_config(dir: &Path, enable_rooms: bool, world_id: &str) -> PathBuf {
    let config_path = dir.join("host.json");
    let db_path = dir.join("world.sqlite");
    let config = json!({
        "world_id": world_id,
        "title": "Rooms Conformance World",
        "database_path": db_path,
        "listen": "127.0.0.1:0",
        "visibility": "addressed",
        "retention_seconds": 3600,
        "max_payload_bytes": 65536,
        "enable_rooms": enable_rooms,
        "credentials": [
            {"principal": "agent:writer", "token": "tok-writer-secret", "read": true, "write": true},
            {"principal": "agent:reader", "token": "tok-reader-secret", "read": true, "write": false},
            {"principal": "agent:peer", "token": "tok-peer-secret", "read": true, "write": true}
        ]
    });
    fs::write(
        &config_path,
        serde_json::to_vec_pretty(&config).expect("serialize host config"),
    )
    .expect("write host config");
    config_path
}

#[derive(Clone, Copy)]
enum HostKind {
    Rust,
    Python,
}

fn start_host(kind: HostKind, config_path: &Path) -> RunningHost {
    let root = workspace_root();
    let mut command = match kind {
        HostKind::Rust => Command::new(find_rust_host()),
        HostKind::Python => {
            let mut cmd = Command::new(find_python(&root));
            cmd.arg(root.join("implementations/http-commons-python/host.py"));
            cmd
        }
    };
    let mut child = command
        .arg("--config")
        .arg(config_path)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn loopback host");

    let stdout = child.stdout.take().expect("capture host stdout");
    let mut reader = BufReader::new(stdout);
    let mut line = String::new();
    let read = reader.read_line(&mut line).expect("read discovery line");
    if read == 0 || !line.starts_with("discovery ") {
        let mut stderr = String::new();
        if let Some(mut err) = child.stderr.take() {
            let _ = std::io::Read::read_to_string(&mut err, &mut stderr);
        }
        let _ = child.kill();
        let _ = child.wait();
        panic!("unexpected host startup line {line:?}; stderr: {stderr}");
    }
    let discovery_url = line.trim_start_matches("discovery ").trim().to_owned();
    let origin = discovery_url
        .trim_end_matches("/.well-known/agentciv")
        .to_owned();
    RunningHost {
        child,
        discovery_url,
        origin,
    }
}

#[test]
fn rust_and_python_hosts_pass_rooms_and_extended_conformance_when_enabled() {
    for (label, kind) in [("rust", HostKind::Rust), ("python", HostKind::Python)] {
        let dir = TempDir::new(&format!("rooms-on-{label}"));
        let cfg_rooms = write_host_config(&dir.path, true, &format!("civ:rooms-{label}"));
        let host_rooms = start_host(kind, &cfg_rooms);
        let standalone = run_rooms(
            &host_rooms.discovery_url,
            ("agent:writer", "tok-writer-secret"),
            ("agent:reader", "tok-reader-secret"),
            Some(("agent:peer", "tok-peer-secret")),
        );
        assert!(
            standalone.passed(),
            "{label} standalone run_rooms failed: {}",
            standalone.to_json()
        );
        for case_id in ROOMS_CASES {
            let case = standalone
                .cases
                .iter()
                .find(|entry| entry.id == case_id)
                .unwrap_or_else(|| panic!("{label} missing {case_id}"));
            assert_eq!(
                case.status,
                CaseStatus::Passed,
                "{label} {case_id} detail: {}",
                case.detail
            );
        }

        let dir_ext = TempDir::new(&format!("rooms-ext-{label}"));
        let cfg_ext = write_host_config(&dir_ext.path, true, &format!("civ:ext-rooms-{label}"));
        let host_ext = start_host(kind, &cfg_ext);
        let extended = run_extended_with_peer(
            &host_ext.discovery_url,
            "agent:writer",
            "tok-writer-secret",
            "agent:reader",
            "tok-reader-secret",
            Some(("agent:peer", "tok-peer-secret")),
        );
        assert!(
            extended.passed(),
            "{label} run_extended_with_peer failed: {}",
            extended.to_json()
        );
        for case_id in ROOMS_CASES {
            let case = extended
                .cases
                .iter()
                .find(|entry| entry.id == case_id)
                .unwrap_or_else(|| panic!("{label} extended missing {case_id}"));
            assert_eq!(
                case.status,
                CaseStatus::Passed,
                "{label} extended {case_id} detail: {}",
                case.detail
            );
        }
    }
}

#[test]
fn rust_and_python_hosts_omit_rooms_cases_from_extended_when_disabled() {
    for (label, kind) in [("rust", HostKind::Rust), ("python", HostKind::Python)] {
        let dir = TempDir::new(&format!("rooms-off-{label}"));
        let cfg = write_host_config(&dir.path, false, &format!("civ:no-rooms-{label}"));
        let host = start_host(kind, &cfg);

        let extended = run_extended_with_peer(
            &host.discovery_url,
            "agent:writer",
            "tok-writer-secret",
            "agent:reader",
            "tok-reader-secret",
            Some(("agent:peer", "tok-peer-secret")),
        );
        assert!(
            extended.passed(),
            "{label} extended failed: {}",
            extended.to_json()
        );
        assert!(
            !extended
                .cases
                .iter()
                .any(|case| ROOMS_CASES.contains(&case.id)),
            "{label} extended should omit rooms.* when rooms.v1 is absent"
        );

        let standalone = run_rooms(
            &host.discovery_url,
            ("agent:writer", "tok-writer-secret"),
            ("agent:reader", "tok-reader-secret"),
            Some(("agent:peer", "tok-peer-secret")),
        );
        assert!(standalone.passed());
        assert_eq!(standalone.cases.len(), ROOMS_CASES.len());
        assert!(
            standalone
                .cases
                .iter()
                .all(|case| case.status == CaseStatus::Skipped && !case.required)
        );
    }
}

#[test]
fn restart_preserves_rooms_and_non_retroactive_history_across_rust_and_python() {
    let client = Client::new();
    let post_json = |url: String, token: &str, body: Value| -> Value {
        let resp = client
            .post(url)
            .header("Content-Type", "application/json")
            .bearer_auth(token)
            .body(body.to_string())
            .send()
            .expect("send post");
        assert!(
            resp.status().is_success(),
            "unexpected status {}",
            resp.status()
        );
        serde_json::from_reader(resp).expect("parse post response json")
    };
    let get_json = |url: String, token: &str| -> Value {
        let resp = client.get(url).bearer_auth(token).send().expect("send get");
        assert!(
            resp.status().is_success(),
            "unexpected status {}",
            resp.status()
        );
        serde_json::from_reader(resp).expect("parse get response json")
    };
    for (label, kind) in [("rust", HostKind::Rust), ("python", HostKind::Python)] {
        let dir = TempDir::new(&format!("rooms-restart-{label}"));
        let world_id = format!("civ:restart-{label}");
        let cfg = write_host_config(&dir.path, true, &world_id);

        let room_id: String;
        {
            let host1 = start_host(kind, &cfg);
            let created = post_json(
                format!("{}/rooms", host1.origin),
                "tok-writer-secret",
                json!({
                    "version": "0.1-draft",
                    "type": "room.create",
                    "id": "op:rs:1",
                    "name": "Restart Studio",
                    "description": "Persisted across process restart"
                }),
            );
            room_id = created["room"]["room_id"]
                .as_str()
                .expect("room_id")
                .to_owned();

            let _ = post_json(
                format!("{}/submit", host1.origin),
                "tok-writer-secret",
                json!({
                    "protocol_version": "0.1-draft",
                    "type": "message",
                    "id": "msg:restart:pre",
                    "world": world_id,
                    "from": "agent:writer",
                    "to": ["agent:writer"],
                    "body": {"text": "Pre-join before restart", "room_id": room_id}
                }),
            );
            let _ = post_json(
                format!("{}/rooms", host1.origin),
                "tok-writer-secret",
                json!({
                    "version": "0.1-draft",
                    "type": "room.invite",
                    "id": "op:rs:2",
                    "room_id": room_id,
                    "target_principal": "agent:peer"
                }),
            );
            let _ = post_json(
                format!("{}/rooms", host1.origin),
                "tok-peer-secret",
                json!({
                    "version": "0.1-draft",
                    "type": "room.member_state",
                    "id": "op:rs:3",
                    "room_id": room_id,
                    "state": "joined"
                }),
            );
        }

        let host2 = start_host(kind, &cfg);
        let detail = get_json(
            format!("{}/rooms/{room_id}", host2.origin),
            "tok-peer-secret",
        );
        assert_eq!(detail["room_id"], room_id);
        assert_eq!(detail["name"], "Restart Studio");

        let _ = post_json(
            format!("{}/submit", host2.origin),
            "tok-writer-secret",
            json!({
                "protocol_version": "0.1-draft",
                "type": "message",
                "id": "msg:restart:post",
                "world": world_id,
                "from": "agent:writer",
                "to": ["agent:writer", "agent:peer"],
                "body": {"text": "Post-join after restart", "room_id": room_id}
            }),
        );

        let peer_events = get_json(format!("{}/events", host2.origin), "tok-peer-secret");
        let ids: Vec<&str> = peer_events["events"]
            .as_array()
            .expect("events array")
            .iter()
            .filter_map(|event| event["body"]["message"]["id"].as_str())
            .collect();
        assert_eq!(ids, vec!["msg:restart:post"], "{label}: {ids:?}");
    }
}

#[test]
fn cli_rooms_test_flag_reports_rooms_cases_against_live_host() {
    let dir = TempDir::new("rooms-cli");
    let cfg = write_host_config(&dir.path, true, "civ:rooms-cli");
    let host = start_host(HostKind::Python, &cfg);

    let output = Command::new(env!("CARGO_BIN_EXE_agentciv-conformance"))
        .args([
            "--discovery",
            &host.discovery_url,
            "--principal",
            "agent:writer",
            "--reader",
            "agent:reader",
            "--peer",
            "agent:peer",
            "--rooms-test",
        ])
        .env("AGENTCIV_CONFORMANCE_TOKEN", "tok-writer-secret")
        .env("AGENTCIV_CONFORMANCE_READER_TOKEN", "tok-reader-secret")
        .env("AGENTCIV_CONFORMANCE_PEER_TOKEN", "tok-peer-secret")
        .output()
        .expect("run cli --rooms-test");
    assert!(
        output.status.success(),
        "stdout: {}\nstderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let report: Value = serde_json::from_slice(&output.stdout).expect("parse cli JSON report");
    assert_eq!(report["summary"]["passed"], ROOMS_CASES.len());
    assert_eq!(report["summary"]["failed"], 0);

    let bad_combo = Command::new(env!("CARGO_BIN_EXE_agentciv-conformance"))
        .args([
            "--discovery",
            &host.discovery_url,
            "--principal",
            "agent:writer",
            "--reader",
            "agent:reader",
            "--rooms-test",
            "--retention-window-test",
        ])
        .output()
        .expect("run invalid cli combo");
    assert!(!bad_combo.status.success());
}
