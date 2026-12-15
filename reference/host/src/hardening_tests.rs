//! Whole-surface review of the request core (2026-12-05): nesting that every page can carry,
//! body framing errors, owner-only storage files, and bounded connections.

use std::io::{Read, Write};
use std::net::TcpStream;
use std::time::{Duration, Instant};

use reqwest::header::{AUTHORIZATION, CONTENT_TYPE};
use serde_json::{Value, json};
use tempfile::tempdir;

use crate::listener::ConnectionLimits;
use crate::tests::{artifact, body_json, client, config};
use crate::validate::MAX_RECORD_DEPTH;
use crate::{Visibility, start_test_host, start_test_host_with_limits};

fn base_of(discovery: &str) -> String {
    discovery
        .trim_end_matches("/.well-known/agentciv")
        .to_owned()
}

/// `body.x` holds `arrays` nested arrays, so the whole record nests `arrays + 2` levels.
fn nested_message(id: &str, arrays: usize) -> Vec<u8> {
    let record = json!({
        "protocol_version": "0.1-draft",
        "type": "message",
        "id": id,
        "world": "civ:local",
        "from": "agent:abc123",
        "to": ["agent:reader"],
        "body": {"x": "PLACEHOLDER"}
    })
    .to_string();
    let nested = format!("{}{}", "[".repeat(arrays), "]".repeat(arrays));
    record.replace("\"PLACEHOLDER\"", &nested).into_bytes()
}

fn post(base: &str, path: &str, body: Vec<u8>) -> (u16, Value) {
    let response = client()
        .post(format!("{base}{path}"))
        .header(CONTENT_TYPE, "application/json")
        .header(AUTHORIZATION, "Bearer token-writer")
        .body(body)
        .send()
        .expect("post");
    let status = response.status().as_u16();
    (status, body_json(response))
}

/// Every page the host serves must parse with serde_json's default nesting limit, which a
/// strict reader uses. A change page wraps a record five levels deeper than the record.
fn pages_parse(base: &str) {
    for path in ["/events", "/changes"] {
        let response = client()
            .get(format!("{base}{path}"))
            .header(AUTHORIZATION, "Bearer token-reader")
            .send()
            .expect("read");
        assert_eq!(response.status().as_u16(), 200, "{path}");
        let text = response.text().expect("text");
        serde_json::from_str::<Value>(&text).expect("a strict reader parses the page");
    }
}

#[tokio::test]
async fn records_nested_past_the_limit_are_malformed_and_every_page_stays_readable() {
    assert_eq!(MAX_RECORD_DEPTH, 64);
    let dir = tempdir().expect("temp");
    let mut settings = config(dir.path(), Visibility::Members);
    settings.max_payload_bytes = 4096;
    let running = start_test_host(settings).await.expect("start");
    let base = base_of(&running.discovery);
    tokio::task::spawn_blocking(move || {
        // 127 levels parsed and were recorded before, and every later read of them failed.
        for arrays in [MAX_RECORD_DEPTH - 1, 125] {
            let (status, problem) = post(&base, "/submit", nested_message("message:deep", arrays));
            assert_eq!(
                (status, problem["code"].as_str()),
                (400, Some("malformed_json")),
                "{arrays}"
            );
        }
        let mut deep = artifact("submission:deep", "agent:abc123", &["agent:reader"]);
        let mut inner = json!([]);
        for _ in 0..MAX_RECORD_DEPTH {
            inner = json!([inner]);
        }
        deep["body"] = json!({ "x": inner });
        let (status, problem) = post(&base, "/collaborate", deep.to_string().into_bytes());
        assert_eq!(
            (status, problem["code"].as_str()),
            (400, Some("malformed_json"))
        );
        let (status, receipt) = post(
            &base,
            "/submit",
            nested_message("message:at-limit", MAX_RECORD_DEPTH - 2),
        );
        assert_eq!(status, 200, "{receipt}");
        pages_parse(&base);
    })
    .await
    .expect("exercise");
}

fn raw_exchange(base: &str, request: &[u8]) -> String {
    let address = base.trim_start_matches("http://");
    let mut stream = TcpStream::connect(address).expect("connect");
    stream
        .set_read_timeout(Some(Duration::from_secs(30)))
        .expect("timeout");
    stream.write_all(request).expect("write");
    let mut response = Vec::new();
    let _ = stream.read_to_end(&mut response);
    String::from_utf8_lossy(&response).into_owned()
}

#[tokio::test]
async fn a_broken_chunked_body_is_malformed_not_too_large() {
    let dir = tempdir().expect("temp");
    let running = start_test_host(config(dir.path(), Visibility::Members))
        .await
        .expect("start");
    let base = base_of(&running.discovery);
    tokio::task::spawn_blocking(move || {
        let head = "POST /submit HTTP/1.1\r\nHost: 127.0.0.1\r\nAuthorization: Bearer token-writer\r\nContent-Type: application/json\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n";
        for body in ["zz\r\n{}\r\n0\r\n\r\n", "2\r\n{}XX0\r\n\r\n"] {
            let response = raw_exchange(&base, format!("{head}{body}").as_bytes());
            assert!(response.starts_with("HTTP/1.1 400 "), "{response}");
            assert!(response.contains("\"malformed_json\""), "{response}");
        }
        let oversized = format!("{head}800\r\n{}\r\n0\r\n\r\n", " ".repeat(0x800));
        let response = raw_exchange(&base, oversized.as_bytes());
        assert!(response.starts_with("HTTP/1.1 413 "), "{response}");
        assert!(response.contains("\"payload_too_large\""), "{response}");
    })
    .await
    .expect("exercise");
}

#[tokio::test]
async fn an_unknown_route_gets_a_problem_document() {
    let dir = tempdir().expect("temp");
    let running = start_test_host(config(dir.path(), Visibility::Members))
        .await
        .expect("start");
    let base = base_of(&running.discovery);
    tokio::task::spawn_blocking(move || {
        for path in ["/nope", "/events/", "/EVENTS"] {
            let response = client().get(format!("{base}{path}")).send().expect("get");
            assert_eq!(response.status().as_u16(), 404, "{path}");
            assert_eq!(
                response
                    .headers()
                    .get(CONTENT_TYPE)
                    .and_then(|value| value.to_str().ok()),
                Some("application/problem+json")
            );
            assert_eq!(body_json(response)["code"], "not_found", "{path}");
        }
    })
    .await
    .expect("exercise");
}

#[cfg(unix)]
#[tokio::test]
async fn new_storage_is_private_to_the_operating_system_user() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempdir().expect("temp");
    let mut settings = config(dir.path(), Visibility::SenderOnly);
    settings.database_path = dir.path().join("private").join("world.sqlite");
    let running = start_test_host(settings).await.expect("start");
    let base = base_of(&running.discovery);
    let mode = |path: &std::path::Path| {
        std::fs::metadata(path)
            .expect("metadata")
            .permissions()
            .mode()
            & 0o777
    };
    assert_eq!(mode(&dir.path().join("private")), 0o700);
    for name in ["world.sqlite", "world.sqlite-wal", "world.sqlite-shm"] {
        let path = dir.path().join("private").join(name);
        assert_eq!(mode(&path), 0o600, "{name}");
    }
    drop(running);
    // An existing file keeps the mode its operator chose.
    let shared = dir.path().join("shared.sqlite");
    std::fs::write(&shared, b"").expect("create");
    std::fs::set_permissions(&shared, std::fs::Permissions::from_mode(0o640)).expect("chmod");
    let mut settings = config(dir.path(), Visibility::SenderOnly);
    settings.database_path = shared.clone();
    let reopened = start_test_host(settings).await.expect("start");
    assert_eq!(mode(&shared), 0o640);
    drop(reopened);
    drop(base);
}

/// Idle connections are closed, and connections past the slot count wait for a slot instead of
/// using the process's descriptors, so a caller holding sockets open cannot stop the host.
#[tokio::test(flavor = "multi_thread")]
async fn silent_connections_close_and_excess_connections_wait_for_a_slot() {
    let dir = tempdir().expect("temp");
    let limits = ConnectionLimits {
        slots: 2,
        idle: Duration::from_secs(1),
    };
    let running = start_test_host_with_limits(config(dir.path(), Visibility::Members), limits)
        .await
        .expect("start");
    let base = base_of(&running.discovery);
    tokio::task::spawn_blocking(move || {
        let address = base.trim_start_matches("http://").to_owned();
        let partial = b"GET /events HTTP/1.1\r\nHost: 127.0.0.1\r\n";
        let mut held = Vec::new();
        for _ in 0..2 {
            let mut stream = TcpStream::connect(&address).expect("connect");
            stream.write_all(partial).expect("partial head");
            held.push(stream);
        }
        std::thread::sleep(Duration::from_millis(200));
        let started = Instant::now();
        let mut waiting = TcpStream::connect(&address).expect("queued connect");
        waiting
            .write_all(b"GET /.well-known/agentciv HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n")
            .expect("request");
        waiting
            .set_read_timeout(Some(Duration::from_millis(300)))
            .expect("timeout");
        let mut first = [0_u8; 16];
        assert!(
            waiting.read(&mut first).is_err(),
            "no slot is free while both are held"
        );
        waiting
            .set_read_timeout(Some(Duration::from_secs(30)))
            .expect("timeout");
        let mut response = Vec::new();
        let _ = waiting.read_to_end(&mut response);
        assert!(
            response.starts_with(b"HTTP/1.1 200 OK"),
            "{}",
            String::from_utf8_lossy(&response)
        );
        assert!(started.elapsed() < Duration::from_secs(20));
        for mut stream in held {
            stream
                .set_read_timeout(Some(Duration::from_secs(30)))
                .expect("timeout");
            let mut rest = Vec::new();
            // The host closes the silent connection; it never answers the partial head.
            let _ = stream.read_to_end(&mut rest);
            assert!(rest.is_empty() || rest.starts_with(b"HTTP/1.1 408"), "{rest:?}");
        }
    })
    .await
    .expect("exercise");
}

/// A keep-alive client that pauses past the idle limit still gets its answers, by
/// reconnecting; a request that is in progress is not cut by the idle limit.
#[tokio::test(flavor = "multi_thread")]
async fn a_pooled_client_survives_the_idle_limit() {
    let dir = tempdir().expect("temp");
    let limits = ConnectionLimits {
        slots: 4,
        idle: Duration::from_millis(500),
    };
    let running = start_test_host_with_limits(config(dir.path(), Visibility::Members), limits)
        .await
        .expect("start");
    let discovery = running.discovery.clone();
    tokio::task::spawn_blocking(move || {
        let http = client();
        for _ in 0..3 {
            let response = http.get(&discovery).send().expect("discover");
            assert_eq!(response.status().as_u16(), 200);
            std::thread::sleep(Duration::from_millis(900));
        }
    })
    .await
    .expect("exercise");
}

#[tokio::test]
async fn non_revision_collaboration_records_may_carry_freeform_supersedes_array() {
    let dir = tempdir().expect("temp");
    let running = start_test_host(config(dir.path(), Visibility::Members))
        .await
        .expect("start");
    let base = base_of(&running.discovery);
    tokio::task::spawn_blocking(move || {
        let mut target = artifact("rev:supersedes-target", "agent:abc123", &["agent:reader"]);
        target["artifact_id"] = json!("artifact:target");
        let (status, receipt) = post(&base, "/collaborate", target.to_string().into_bytes());
        assert_eq!(status, 200, "target artifact: {receipt}");

        for (kind, id) in [
            ("objection", "obj:supersedes"),
            ("decline", "dec:supersedes"),
        ] {
            let record = json!({
                "protocol_version": "0.1-draft",
                "type": kind,
                "id": id,
                "world": "civ:local",
                "from": "agent:abc123",
                "to": ["agent:reader"],
                "artifact_id": "artifact:target",
                "target_from": "agent:abc123",
                "revision": 1,
                "supersedes": ["freeform-note", 42],
                "body": {"reason": "non-revision records do not index supersedes"}
            });
            let (status, receipt) = post(&base, "/collaborate", record.to_string().into_bytes());
            assert_eq!(status, 200, "{kind}: {receipt}");
        }
    })
    .await
    .expect("exercise");
}

#[tokio::test]
async fn failed_startup_after_valid_operator_files_leaves_database_untouched() {
    let dir = tempdir().expect("temp");
    let charter_path = dir.path().join("charter.txt");
    std::fs::write(&charter_path, "Room charter text.\n").expect("charter");
    let mut settings = config(dir.path(), Visibility::Members);
    settings.charter = Some(crate::CharterConfig {
        path: charter_path,
        media_type: "text/plain".to_owned(),
    });
    // Point peers_path at a missing file so discovery verification fails during startup.
    settings.discovery.peers_path = Some(dir.path().join("missing-peers.json"));
    assert!(
        start_test_host(settings.clone()).await.is_err(),
        "missing peer list must fail startup"
    );
    assert!(
        !settings.database_path.exists(),
        "failed startup must not create or mutate the sqlite database"
    );
}
