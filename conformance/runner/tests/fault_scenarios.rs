//! Integration tests for `agentciv-conformance serve-scenario` (`#589`).

use agentciv_conformance::faults::{Outcome, load_scenario, parse_scenario_str, serve_scenario};
use std::fs;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

struct TempScratch(PathBuf);

impl TempScratch {
    fn new(prefix: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "{prefix}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempScratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn all_ten_client_fault_manifests_parse_and_validate() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../clients/scenarios");
    let mut count = 0usize;
    for entry in fs::read_dir(&dir).expect("read scenarios directory") {
        let entry = entry.expect("dir entry");
        let path = entry.path();
        if path.extension().and_then(|s| s.to_str()) == Some("json") {
            let loaded = load_scenario(&path)
                .unwrap_or_else(|e| panic!("manifest {} failed: {e}", path.display()));
            assert!(!loaded.steps.is_empty());
            assert!(!loaded.must_not.is_empty());
            count += 1;
        }
    }
    assert_eq!(count, 10);
}

#[test]
fn parse_and_serve_scenario_rejects_invalid_configs_and_non_loopback_binds() {
    assert!(parse_scenario_str("{bad json").is_err());
    let both_bodies = r#"{
        "format": "agentciv-client-fault-scenario/0.1-draft",
        "id": "both-bodies",
        "title": "Both bodies",
        "source_behavior": "test",
        "world_id": "civ:test",
        "expected_outcome": "refused",
        "must_not": ["echo_token"],
        "steps": [{
            "method": "GET",
            "path_prefix": "/events",
            "status": 200,
            "body": {},
            "body_raw": "{}"
        }]
    }"#;
    assert!(parse_scenario_str(both_bodies).is_err());

    let valid = load_scenario(
        &Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../clients/scenarios/id-conflict-retry-409.json"),
    )
    .unwrap();
    let non_loopback: SocketAddr = "0.0.0.0:8787".parse().unwrap();
    assert!(serve_scenario(&valid, non_loopback, Duration::from_secs(2), None).is_err());
    let loopback: SocketAddr = "127.0.0.1:0".parse().unwrap();
    assert!(serve_scenario(&valid, loopback, Duration::from_secs(0), None).is_err());
}

#[test]
fn cli_serve_scenario_replays_faults_and_omits_bearer_tokens_from_transcript() {
    let tmp = TempScratch::new("agentciv-fault-cli-test");
    let manifest_path = tmp.path().join("custom.json");
    let report_path = tmp.path().join("report.json");
    let secret = "fault-cli-secret-token";

    fs::write(
        &manifest_path,
        serde_json::json!({
            "format": "agentciv-client-fault-scenario/0.1-draft",
            "id": "cli-fault-replay",
            "title": "CLI replay with truncation and drop",
            "source_behavior": "synthetic test",
            "world_id": "civ:cli-fault",
            "expected_outcome": "uncertain",
            "must_not": ["echo_token"],
            "steps": [
                {
                    "method": "GET",
                    "path_prefix": "/.well-known/agentciv",
                    "status": 200,
                    "headers": {"Content-Type": "application/json"},
                    "body": {"submit": "{{origin}}/submit"}
                },
                {
                    "method": "GET",
                    "path_prefix": "/events",
                    "status": 200,
                    "body": {"protocol_version": "0.1-draft", "type": "event_page", "world": "civ:cli-fault", "events": [], "next_cursor": "c1", "has_more": false},
                    "truncate_bytes": 12
                },
                {
                    "method": "POST",
                    "path_prefix": "/submit",
                    "status": 0,
                    "close_without_response": true
                }
            ]
        })
        .to_string(),
    )
    .unwrap();

    let mut child = Command::new(env!("CARGO_BIN_EXE_agentciv-conformance"))
        .args([
            "serve-scenario",
            manifest_path.to_str().unwrap(),
            "--listen",
            "127.0.0.1:0",
            "--report",
            report_path.to_str().unwrap(),
            "--timeout-seconds",
            "15",
        ])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();

    let mut stdout = child.stdout.take().unwrap();
    let mut line_buf = [0u8; 512];
    let mut collected = Vec::new();
    let discovery_line = loop {
        let n = stdout.read(&mut line_buf).unwrap();
        assert!(n > 0, "unexpected EOF before discovery banner");
        collected.extend_from_slice(&line_buf[..n]);
        if let Some(pos) = collected.iter().position(|b| *b == b'\n') {
            break String::from_utf8(collected[..pos].to_vec()).unwrap();
        }
    };
    let origin = discovery_line
        .trim()
        .strip_prefix("discovery ")
        .and_then(|url| url.strip_suffix("/.well-known/agentciv"))
        .unwrap();
    let addr: SocketAddr = origin.strip_prefix("http://").unwrap().parse().unwrap();

    // Step 0: discovery + {{origin}} substitution
    let mut s0 = TcpStream::connect(addr).unwrap();
    s0.write_all(
        b"GET /.well-known/agentciv HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n",
    )
    .unwrap();
    let mut r0 = String::new();
    s0.read_to_string(&mut r0).unwrap();
    assert!(r0.contains(&format!("{origin}/submit")));

    // Step 1: truncated body
    let mut s1 = TcpStream::connect(addr).unwrap();
    s1.write_all(
        format!(
            "GET /events?after=c0 HTTP/1.1\r\nHost: 127.0.0.1\r\nAuthorization: Bearer {secret}\r\nConnection: close\r\n\r\n"
        )
        .as_bytes(),
    )
    .unwrap();
    let mut r1 = Vec::new();
    let _ = s1.read_to_end(&mut r1);
    let r1_text = String::from_utf8_lossy(&r1);
    let (_, body1) = r1_text.split_once("\r\n\r\n").unwrap();
    assert_eq!(body1.len(), 12);

    // Step 2: closed without response
    let mut s2 = TcpStream::connect(addr).unwrap();
    s2.write_all(
        format!(
            "POST /submit HTTP/1.1\r\nHost: 127.0.0.1\r\nAuthorization: Bearer {secret}\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{{}}"
        )
        .as_bytes(),
    )
    .unwrap();
    let mut r2 = Vec::new();
    let _ = s2.read_to_end(&mut r2);
    assert!(r2.is_empty());

    let status = child.wait().unwrap();
    assert!(status.success());

    let transcript_text = fs::read_to_string(&report_path).unwrap();
    assert!(!transcript_text.contains(secret));
    let transcript: serde_json::Value = serde_json::from_str(&transcript_text).unwrap();
    assert_eq!(transcript["completed"], true);
    assert_eq!(transcript["served_steps"], 3);
    assert_eq!(
        Outcome::parse(transcript["expected_outcome"].as_str().unwrap()).unwrap(),
        Outcome::Uncertain
    );
    assert_eq!(transcript["requests"][2]["closed_without_response"], true);
}

#[test]
fn outcomes_raw_bodies_unexpected_requests_stdout_transcript_and_cli_errors() {
    for (raw, expected) in [
        ("complete", Outcome::Complete),
        ("position_lost", Outcome::PositionLost),
        ("rebuilt", Outcome::Rebuilt),
        ("capacity", Outcome::Capacity),
        ("wait", Outcome::Wait),
        ("not_recorded", Outcome::NotRecorded),
        ("uncertain", Outcome::Uncertain),
        ("refused", Outcome::Refused),
    ] {
        let parsed = Outcome::parse(raw).unwrap();
        assert_eq!(parsed, expected);
        assert_eq!(parsed.as_str(), raw);
    }
    assert!(Outcome::parse("unknown").is_none());

    let tmp = TempScratch::new("agentciv-fault-extra");
    assert!(load_scenario(&tmp.path().join("missing.json")).is_err());

    let close_with_body = r#"{
        "format": "agentciv-client-fault-scenario/0.1-draft",
        "id": "close-with-body",
        "title": "Close with body invalid",
        "source_behavior": "test",
        "world_id": "civ:test",
        "expected_outcome": "uncertain",
        "must_not": ["echo_token"],
        "steps": [{
            "method": "POST",
            "path_prefix": "/submit",
            "status": 0,
            "body": {},
            "close_without_response": true
        }]
    }"#;
    assert!(parse_scenario_str(close_with_body).is_err());

    // CLI usage & argument validation errors
    let bin = env!("CARGO_BIN_EXE_agentciv-conformance");
    for args in [
        vec!["serve-scenario"],
        vec!["serve-scenario", "missing.json", "--listen", "not-an-addr"],
        vec![
            "serve-scenario",
            "missing.json",
            "--timeout-seconds",
            "nope",
        ],
        vec!["serve-scenario", "missing.json", "--bogus", "1"],
    ] {
        let out = Command::new(bin).args(&args).output().unwrap();
        assert!(!out.status.success(), "{args:?}");
    }

    // body_raw + path_prefix: "/" + stdout transcript without --report
    let raw_manifest = tmp.path().join("raw.json");
    fs::write(
        &raw_manifest,
        serde_json::json!({
            "format": "agentciv-client-fault-scenario/0.1-draft",
            "id": "raw-body-root",
            "title": "Raw body and root path prefix",
            "source_behavior": "test",
            "world_id": "civ:raw",
            "expected_outcome": "complete",
            "must_not": ["echo_token"],
            "steps": [{
                "method": "GET",
                "path_prefix": "/",
                "status": 200,
                "headers": {"Content-Type": "text/plain"},
                "body_raw": "hello from {{origin}}"
            }]
        })
        .to_string(),
    )
    .unwrap();

    let mut child = Command::new(bin)
        .args(["serve-scenario", raw_manifest.to_str().unwrap()])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdout = child.stdout.take().unwrap();
    let mut line_buf = [0u8; 512];
    let mut first = Vec::new();
    let banner = loop {
        let n = stdout.read(&mut line_buf).unwrap();
        assert!(n > 0);
        first.extend_from_slice(&line_buf[..n]);
        if let Some(pos) = first.iter().position(|b| *b == b'\n') {
            break String::from_utf8(first[..pos].to_vec()).unwrap();
        }
    };
    let rest_offset = first.iter().position(|b| *b == b'\n').unwrap() + 1;
    let origin = banner
        .trim()
        .strip_prefix("discovery ")
        .and_then(|u| u.strip_suffix("/.well-known/agentciv"))
        .unwrap();
    let addr: SocketAddr = origin.strip_prefix("http://").unwrap().parse().unwrap();

    let mut s = TcpStream::connect(addr).unwrap();
    s.write_all(b"GET /anything HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n")
        .unwrap();
    let mut resp = String::new();
    s.read_to_string(&mut resp).unwrap();
    assert!(resp.contains(&format!("hello from {origin}")));

    let mut tail = first[rest_offset..].to_vec();
    stdout.read_to_end(&mut tail).unwrap();
    assert!(child.wait().unwrap().success());
    let stdout_transcript: serde_json::Value =
        serde_json::from_str(String::from_utf8(tail).unwrap().trim()).unwrap();
    assert_eq!(stdout_transcript["completed"], true);

    // Unexpected request mismatch returns 500 and completed == false
    let scenario = load_scenario(&raw_manifest).unwrap();
    let (tx_addr, tx_thread) = {
        let s_clone = scenario.clone();
        let report_file = tmp.path().join("mismatch.json");
        let report_clone = report_file.clone();
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let bound = listener.local_addr().unwrap();
        drop(listener);
        let h = std::thread::spawn(move || {
            serve_scenario(&s_clone, bound, Duration::from_secs(5), Some(&report_clone)).unwrap()
        });
        (bound, (h, report_file))
    };
    // Wait briefly until port accepts
    let mut wrong_stream = loop {
        match TcpStream::connect(tx_addr) {
            Ok(conn) => break conn,
            Err(_) => std::thread::sleep(Duration::from_millis(10)),
        }
    };
    wrong_stream
        .write_all(b"POST /wrong HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
        .unwrap();
    let mut wrong_resp = String::new();
    wrong_stream.read_to_string(&mut wrong_resp).unwrap();
    assert!(wrong_resp.contains("500 Internal Server Error"));
    assert!(wrong_resp.contains("unexpected_request"));
    let transcript_mismatch = tx_thread.0.join().unwrap();
    assert!(!transcript_mismatch.completed);
    assert!(!transcript_mismatch.requests[0].matched);
}
