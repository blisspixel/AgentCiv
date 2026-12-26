use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};
use std::thread;

use serde_json::json;

use super::{ROOMS_CASES, advertised, check_room_descriptor, run_rooms, valid_room_id};
use crate::{CaseStatus, MISSING_PEER};

fn spawn_sequence_server(
    handler: impl Fn(String, String) -> (String, String, String, Vec<(String, String)>)
    + Send
    + Sync
    + 'static,
) -> (String, thread::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind mock rooms listener");
    let addr = listener.local_addr().expect("mock addr");
    let handler = Arc::new(handler);
    let handle = thread::spawn(move || {
        // Handle up to 32 sequential test HTTP connections before returning cleanly.
        listener.set_nonblocking(false).ok();
        let mut count = 0usize;
        while count < 32 {
            let Ok((mut stream, _)) = listener.accept() else {
                break;
            };
            count += 1;
            let mut raw = Vec::new();
            let mut buf = [0u8; 4096];
            let mut header_end = None;
            let mut content_len = 0usize;
            while let Ok(read) = stream.read(&mut buf) {
                if read == 0 {
                    break;
                }
                raw.extend_from_slice(&buf[..read]);
                if header_end.is_none()
                    && let Some(pos) = raw.windows(4).position(|part| part == b"\r\n\r\n")
                {
                    header_end = Some(pos + 4);
                    let headers = String::from_utf8_lossy(&raw[..pos]);
                    for line in headers.lines() {
                        if let Some((name, value)) = line.split_once(':')
                            && name.trim().eq_ignore_ascii_case("content-length")
                        {
                            content_len = value.trim().parse().unwrap_or(0);
                        }
                    }
                }
                if let Some(end) = header_end
                    && raw.len() >= end + content_len
                {
                    break;
                }
            }
            let text = String::from_utf8_lossy(&raw);
            let request_line = text.lines().next().unwrap_or_default().to_owned();
            if request_line == "GET /__stop HTTP/1.1" {
                let _ = stream.write_all(
                    b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok",
                );
                break;
            }
            let auth = text
                .lines()
                .find(|line| line.to_ascii_lowercase().starts_with("authorization:"))
                .unwrap_or_default()
                .to_owned();
            let (status, media_type, body, extra_headers) = handler(request_line, auth);
            let mut headers = String::new();
            for (name, value) in extra_headers {
                headers.push_str(&format!("{name}: {value}\r\n"));
            }
            let response = format!(
                "HTTP/1.1 {status}\r\nContent-Type: {media_type}\r\nContent-Length: {}\r\n{headers}Connection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = stream.write_all(response.as_bytes());
        }
    });
    (format!("http://{addr}/.well-known/agentciv"), handle)
}

fn shutdown_mock(discovery_url: &str, handle: thread::JoinHandle<()>) {
    let stop_url = discovery_url.replace("/.well-known/agentciv", "/__stop");
    let _ = reqwest::blocking::get(stop_url);
    let _ = handle.join();
}

fn problem_body(status: u16, code: &str, title: &str) -> String {
    json!({
        "type": format!("https://agentciv.io/problems/{code}"),
        "title": title,
        "status": status,
        "code": code,
    })
    .to_string()
}

#[test]
fn validation_helpers_accept_canonical_descriptors_and_reject_bad_ids() {
    assert!(valid_room_id("room:0123456789abcdef01234567"));
    assert!(!valid_room_id("room:0123456789ABCDEF01234567"));
    assert!(!valid_room_id("room:short"));
    assert!(!valid_room_id("other:0123456789abcdef01234567"));

    let descriptor = json!({
        "room_id": "room:0123456789abcdef01234567",
        "world": "civ:test",
        "name": "Studio",
        "description": null,
        "history_visibility": "addressed_at_send_time",
        "archived": false,
        "members": [{"principal": "agent:writer", "role": "steward"}],
        "invited": [],
        "created_by": "agent:writer",
        "created_at": "2026-12-25T00:00:00Z",
        "updated_at": "2026-12-25T00:00:00Z",
        "revision": 1
    });
    assert!(check_room_descriptor(&descriptor).is_ok());

    let mut invalid = descriptor.clone();
    invalid["room_id"] = json!("bad");
    assert!(check_room_descriptor(&invalid).is_err());

    assert!(advertised(&json!({"capabilities": ["rooms.v1"]})));
    assert!(!advertised(&json!({"capabilities": ["events.changes"]})));
}

#[test]
fn run_rooms_validates_credentials_and_skips_when_not_advertised() {
    let empty_writer = run_rooms(
        "http://127.0.0.1:9/.well-known/agentciv",
        ("", "tok-w"),
        ("agent:r", "tok-r"),
        None,
    );
    assert!(!empty_writer.passed());
    assert_eq!(empty_writer.cases[0].id, "credential.input");

    let bad_peer = run_rooms(
        "http://127.0.0.1:9/.well-known/agentciv",
        ("agent:w", "tok-w"),
        ("agent:r", "tok-r"),
        Some(("agent:w", "tok-p")),
    );
    assert!(!bad_peer.passed());
    assert_eq!(bad_peer.cases[0].id, "credential.input");

    let base_world = Arc::new(Mutex::new(String::new()));
    let world_slot = Arc::clone(&base_world);
    let (discovery, handle) = spawn_sequence_server(move |req, _| {
        let base = world_slot.lock().expect("base").clone();
        if req.starts_with("GET /.well-known/agentciv ") {
            let world = json!({
                "protocol_version": "0.1-draft",
                "profile": "http-commons/0.1-draft",
                "type": "world",
                "id": "civ:no-rooms",
                "title": "Plain World",
                "history": {"visibility": "addressed", "retention_seconds": 3600},
                "limits": {"max_payload_bytes": 4096},
                "capabilities": ["events.read", "messages.submit"],
                "endpoints": {
                    "events": format!("{base}/events"),
                    "submit": format!("{base}/submit")
                },
                "authentication": {
                    "events": "bearer",
                    "submit": "bearer"
                }
            });
            return (
                "200 OK".to_owned(),
                "application/json".to_owned(),
                world.to_string(),
                vec![],
            );
        }
        (
            "404 Not Found".to_owned(),
            "application/problem+json".to_owned(),
            problem_body(404, "not_found", "Not found"),
            vec![("Cache-Control".to_owned(), "no-store".to_owned())],
        )
    });
    *base_world.lock().expect("base") = discovery
        .trim_end_matches("/.well-known/agentciv")
        .to_owned();
    let report = run_rooms(
        &discovery,
        ("agent:w", "tok-w-secret"),
        ("agent:r", "tok-r-secret"),
        None,
    );
    shutdown_mock(&discovery, handle);
    assert!(report.passed());
    assert_eq!(report.cases.len(), ROOMS_CASES.len());
    assert!(
        report
            .cases
            .iter()
            .all(|case| case.status == CaseStatus::Skipped && !case.required)
    );
}

#[test]
fn run_rooms_detects_missing_auth_and_leaked_secret_redaction() {
    let base_url = Arc::new(Mutex::new(String::new()));
    let slot = Arc::clone(&base_url);
    let writer_secret = "tok-writer-never-leak";
    let (discovery, handle) = spawn_sequence_server(move |req, auth| {
        let base = slot.lock().expect("base").clone();
        if req.starts_with("GET /.well-known/agentciv ") {
            let world = json!({
                "protocol_version": "0.1-draft",
                "profile": "http-commons/0.1-draft",
                "type": "world",
                "id": "civ:mock-rooms",
                "title": "Mock Rooms",
                "history": {"visibility": "addressed", "retention_seconds": 3600},
                "limits": {"max_payload_bytes": 4096},
                "capabilities": ["events.read", "messages.submit", "rooms.v1"],
                "endpoints": {
                    "events": format!("{base}/events"),
                    "submit": format!("{base}/submit"),
                    "rooms": format!("{base}/rooms")
                },
                "authentication": {
                    "events": "bearer",
                    "submit": "bearer",
                    "rooms": "bearer"
                }
            });
            return (
                "200 OK".to_owned(),
                "application/json".to_owned(),
                world.to_string(),
                vec![],
            );
        }
        if req.starts_with("GET /rooms ") && auth.is_empty() {
            return (
                "200 OK".to_owned(),
                "application/json".to_owned(),
                json!({"rooms": []}).to_string(),
                vec![("Cache-Control".to_owned(), "no-store".to_owned())],
            );
        }
        if req.starts_with("POST /rooms ") {
            return (
                "500 Internal Server Error".to_owned(),
                "application/problem+json".to_owned(),
                problem_body(500, "internal_error", &format!("echo {writer_secret}")),
                vec![("Cache-Control".to_owned(), "no-store".to_owned())],
            );
        }
        (
            "400 Bad Request".to_owned(),
            "application/problem+json".to_owned(),
            problem_body(400, "invalid_record", "Bad"),
            vec![("Cache-Control".to_owned(), "no-store".to_owned())],
        )
    });
    *base_url.lock().expect("base") = discovery
        .trim_end_matches("/.well-known/agentciv")
        .to_owned();
    let report = run_rooms(
        &discovery,
        ("agent:w", writer_secret),
        ("agent:r", "tok-reader-never-leak"),
        None,
    );
    shutdown_mock(&discovery, handle);
    assert!(!report.passed());
    assert_eq!(report.cases[0].id, "rooms.discovery");
    assert_eq!(report.cases[0].status, CaseStatus::Failed);
    let dumped = report.to_json().to_string();
    assert!(!dumped.contains(writer_secret));
}

#[test]
fn missing_peer_marks_invite_and_history_cases_as_required_skips() {
    let base_url = Arc::new(Mutex::new(String::new()));
    let slot = Arc::clone(&base_url);
    let created_room = json!({
        "room_id": "room:0123456789abcdef01234567",
        "world": "civ:mock-rooms",
        "name": "Studio",
        "description": "Persistent conformance room",
        "history_visibility": "addressed_at_send_time",
        "archived": false,
        "members": [{"principal": "agent:w", "role": "steward"}],
        "invited": [],
        "created_by": "agent:w",
        "created_at": "2026-12-25T00:00:00Z",
        "updated_at": "2026-12-25T00:00:00Z",
        "revision": 1
    });
    let archived_room = {
        let mut r = created_room.clone();
        r["archived"] = json!(true);
        r
    };
    let (discovery, handle) = spawn_sequence_server(move |req, auth| {
        let base = slot.lock().expect("base").clone();
        if req.starts_with("GET /.well-known/agentciv ") {
            return (
                "200 OK".to_owned(),
                "application/json".to_owned(),
                json!({
                    "protocol_version": "0.1-draft",
                    "profile": "http-commons/0.1-draft",
                    "type": "world",
                    "id": "civ:mock-rooms",
                    "title": "Mock Rooms",
                    "history": {"visibility": "addressed", "retention_seconds": 3600},
                    "limits": {"max_payload_bytes": 4096},
                    "capabilities": ["events.read", "messages.submit", "rooms.v1"],
                    "endpoints": {
                        "events": format!("{base}/events"),
                        "submit": format!("{base}/submit"),
                        "rooms": format!("{base}/rooms")
                    },
                    "authentication": {
                        "events": "bearer",
                        "submit": "bearer",
                        "rooms": "bearer"
                    }
                })
                .to_string(),
                vec![],
            );
        }
        if req.starts_with("GET /rooms ") && auth.is_empty() {
            return (
                "401 Unauthorized".to_owned(),
                "application/problem+json".to_owned(),
                problem_body(401, "authentication_required", "Auth"),
                vec![
                    ("WWW-Authenticate".to_owned(), "Bearer".to_owned()),
                    ("Cache-Control".to_owned(), "no-store".to_owned()),
                ],
            );
        }
        if req.starts_with("GET /rooms ") {
            return (
                "200 OK".to_owned(),
                "application/json".to_owned(),
                json!({"rooms": []}).to_string(),
                vec![("Cache-Control".to_owned(), "no-store".to_owned())],
            );
        }
        if req.starts_with("POST /rooms ") && auth.contains("tok-r") {
            return (
                "403 Forbidden".to_owned(),
                "application/problem+json".to_owned(),
                problem_body(403, "forbidden", "Read only"),
                vec![("Cache-Control".to_owned(), "no-store".to_owned())],
            );
        }
        if req.starts_with("GET /rooms/bad-room-id ") {
            return (
                "404 Not Found".to_owned(),
                "application/problem+json".to_owned(),
                problem_body(404, "not_found", "Room not found"),
                vec![("Cache-Control".to_owned(), "no-store".to_owned())],
            );
        }
        if req.starts_with("GET /rooms/room:") {
            return (
                "404 Not Found".to_owned(),
                "application/problem+json".to_owned(),
                problem_body(404, "not_found", "Missing"),
                vec![("Cache-Control".to_owned(), "no-store".to_owned())],
            );
        }
        if req.starts_with("POST /rooms ") {
            return (
                "201 Created".to_owned(),
                "application/json".to_owned(),
                json!({"operation_id": "op:1", "room": archived_room}).to_string(),
                vec![("Cache-Control".to_owned(), "no-store".to_owned())],
            );
        }
        (
            "404 Not Found".to_owned(),
            "application/problem+json".to_owned(),
            problem_body(404, "not_found", "Missing"),
            vec![("Cache-Control".to_owned(), "no-store".to_owned())],
        )
    });
    *base_url.lock().expect("base") = discovery
        .trim_end_matches("/.well-known/agentciv")
        .to_owned();
    let report = run_rooms(&discovery, ("agent:w", "tok-w"), ("agent:r", "tok-r"), None);
    shutdown_mock(&discovery, handle);
    assert!(!report.passed());
    assert_eq!(report.cases[0].status, CaseStatus::Passed);
    assert_eq!(report.cases[1].status, CaseStatus::Failed);
    let non_retro = report
        .cases
        .iter()
        .find(|case| case.id == "rooms.non_retroactive_history")
        .expect("non-retroactive case present");
    assert_eq!(non_retro.status, CaseStatus::Skipped);
    assert!(non_retro.required);
    assert_eq!(non_retro.detail, MISSING_PEER);
}
