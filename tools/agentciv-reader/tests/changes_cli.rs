//! Integration tests for `agentciv-reader changes` (`#539`).

use agentciv_reader::changes::{read_changes, resume_changes};
use agentciv_reader::http::Config;
use agentciv_reader::{Budgets, Error, Traversal};
use serde_json::{Value, json};
use std::fs;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::process::Command;
use tempfile::TempDir;

struct HttpReply {
    status: u16,
    content_type: &'static str,
    cache_control: Option<&'static str>,
    body: String,
}

impl HttpReply {
    fn json(body: String) -> Self {
        Self {
            status: 200,
            content_type: "application/json",
            cache_control: Some("no-store"),
            body,
        }
    }

    fn problem(status: u16, code: &str) -> Self {
        Self {
            status,
            content_type: "application/problem+json",
            cache_control: Some("no-store"),
            body: json!({
                "type": "https://agentciv.io/problems/changes",
                "title": "problem",
                "status": status,
                "code": code,
                "detail": "private-server-detail"
            })
            .to_string(),
        }
    }
}

fn serve_sequence<F>(make_replies: F) -> (String, std::thread::JoinHandle<Vec<String>>)
where
    F: FnOnce(&str) -> Vec<HttpReply>,
{
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let origin = format!("http://{}", listener.local_addr().unwrap());
    let replies = make_replies(&origin);
    let handle = std::thread::spawn(move || {
        let mut seen = Vec::new();
        for reply in replies {
            let (mut stream, _) = listener.accept().unwrap();
            let mut buf = [0u8; 4096];
            let n = stream.read(&mut buf).unwrap();
            let req = String::from_utf8_lossy(&buf[..n]).into_owned();
            seen.push(req);
            let reason = match reply.status {
                200 => "OK",
                400 => "Bad Request",
                401 => "Unauthorized",
                403 => "Forbidden",
                410 => "Gone",
                429 => "Too Many Requests",
                _ => "Internal Server Error",
            };
            let cc = reply
                .cache_control
                .map(|v| format!("Cache-Control: {v}\r\n"))
                .unwrap_or_default();
            let head = format!(
                "HTTP/1.1 {} {reason}\r\nContent-Type: {}\r\n{cc}Content-Length: {}\r\nConnection: close\r\n\r\n",
                reply.status,
                reply.content_type,
                reply.body.len()
            );
            stream.write_all(head.as_bytes()).unwrap();
            stream.write_all(reply.body.as_bytes()).unwrap();
        }
        seen
    });
    (origin, handle)
}

fn discovery(origin: &str, world: &str, with_changes: bool) -> HttpReply {
    let mut caps = vec!["events.read", "messages.submit"];
    let mut endpoints = json!({
        "events": format!("{origin}/events"),
        "submit": format!("{origin}/submit")
    });
    if with_changes {
        caps.push("events.changes");
        endpoints["changes"] = json!(format!("{origin}/changes"));
    }
    HttpReply::json(
        json!({
            "protocol_version": "0.1-draft",
            "type": "world",
            "profile": "http-commons/0.1-draft",
            "id": world,
            "title": "Test World",
            "capabilities": caps,
            "endpoints": endpoints,
            "history": {"visibility": "addressed", "retention_seconds": 86400},
            "authentication": {"events": "bearer", "submit": "bearer"},
            "limits": {"max_payload_bytes": 16384}
        })
        .to_string(),
    )
}

fn invoke(args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_agentciv-reader"))
        .args(args)
        .output()
        .unwrap()
}

#[test]
fn cli_changes_preserves_exact_spans_across_pagination_and_resumes() {
    let world = "civ:changes-cli";
    let ev1_raw = r#"{  "protocol_version":"0.1-draft",  "type":"event",  "id":"event:a1",  "world":"civ:changes-cli",  "sequence":1,  "timestamp":"2026-12-01T00:00:00Z",  "kind":"artifact.recorded",  "actor":"agent:a",  "body":{"artifact_revision":{"protocol_version":"0.1-draft","type":"artifact_revision","id":"submission:a1","artifact_id":"art:1","world":"civ:changes-cli","from":"agent:a","to":["agent:a"],"revision":1,"media_type":"application/json","body":{"text":"v1"}}}, "note": "keep \u0077hitespace" }"#;
    let ev1_withdrawn = r#"{"protocol_version":"0.1-draft","type":"event","id":"event:a1","world":"civ:changes-cli","sequence":1,"timestamp":"2026-12-01T00:00:00Z","kind":"artifact.withdrawn","actor":"agent:a","body":{}}"#;
    let ev2_redacted = r#"{"protocol_version":"0.1-draft","type":"event","id":"event:b2","world":"civ:changes-cli","sequence":2,"timestamp":"2026-12-01T00:01:00Z","kind":"event.redacted","actor":"agent:b","body":{}}"#;

    let placeholder = "http://127.0.0.1:9";
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let origin = format!("http://{}", listener.local_addr().unwrap());
    let disc = discovery(&origin, world, true);
    let page1 = HttpReply::json(format!(
        r#"{{"protocol_version":"0.1-draft","type":"change_page","world":"{world}","changes":[{{"change":"recorded","changed_at":"2026-12-01T00:00:00Z","event":{ev1_raw}}}],"next_cursor":"chg-1","has_more":true}}"#
    ));
    let page2 = HttpReply::json(format!(
        r#"{{"protocol_version":"0.1-draft","type":"change_page","world":"{world}","changes":[{{"change":"withdrawn","changed_at":"2026-12-01T00:05:00Z","event":{ev1_withdrawn}}}],"next_cursor":"chg-2","has_more":false}}"#
    ));
    let disc2 = discovery(&origin, world, true);
    let page3_empty = HttpReply::json(format!(
        r#"{{"protocol_version":"0.1-draft","type":"change_page","world":"{world}","changes":[],"next_cursor":"chg-2","has_more":false}}"#
    ));
    let disc3 = discovery(&origin, world, true);
    let page4 = HttpReply::json(format!(
        r#"{{"protocol_version":"0.1-draft","type":"change_page","world":"{world}","changes":[{{"change":"redacted","changed_at":"2026-12-01T00:10:00Z","event":{ev2_redacted}}}],"next_cursor":"chg-3","has_more":false}}"#
    ));

    let handle = std::thread::spawn(move || {
        let mut reqs = Vec::new();
        for reply in [disc, page1, page2, disc2, page3_empty, disc3, page4] {
            let (mut stream, _) = listener.accept().unwrap();
            let mut buf = [0u8; 4096];
            let n = stream.read(&mut buf).unwrap();
            reqs.push(String::from_utf8_lossy(&buf[..n]).into_owned());
            let cc = reply
                .cache_control
                .map(|v| format!("Cache-Control: {v}\r\n"))
                .unwrap_or_default();
            let head = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\n{cc}Content-Length: {}\r\nConnection: close\r\n\r\n",
                reply.body.len()
            );
            stream.write_all(head.as_bytes()).unwrap();
            stream.write_all(reply.body.as_bytes()).unwrap();
        }
        reqs
    });
    let _ = placeholder;

    let tmp = TempDir::new().unwrap();
    let cfg = tmp.path().join("cfg.json");
    fs::write(
        &cfg,
        json!({"origin": origin, "token": "changes-secret-tok", "world": world}).to_string(),
    )
    .unwrap();

    // 1. Initial paginated read
    let first = invoke(&["changes", cfg.to_str().unwrap()]);
    assert!(
        first.status.success(),
        "{}",
        String::from_utf8_lossy(&first.stderr)
    );
    assert!(first.stderr.is_empty());
    let first_json: Value = serde_json::from_slice(&first.stdout).unwrap();
    assert_eq!(first_json["next_cursor"], "chg-2");
    assert_eq!(first_json["report"]["pages"], 2);
    assert_eq!(first_json["report"]["entries"], 2);
    assert_eq!(first_json["report"]["recorded"], 1);
    assert_eq!(first_json["report"]["withdrawn"], 1);
    assert_eq!(first_json["report"]["redacted"], 0);
    assert_eq!(first_json["report"]["reached_end"], true);
    assert_eq!(first_json["changes"][0]["event_json"], ev1_raw);
    assert_eq!(first_json["changes"][1]["event_json"], ev1_withdrawn);

    // 2. Idle resume returns 0 changes and preserves chg-2 cursor cleanly
    let prev_path = tmp.path().join("prev.json");
    fs::write(&prev_path, &first.stdout).unwrap();
    let idle = invoke(&[
        "changes",
        cfg.to_str().unwrap(),
        prev_path.to_str().unwrap(),
    ]);
    assert!(idle.status.success());
    let idle_json: Value = serde_json::from_slice(&idle.stdout).unwrap();
    assert_eq!(idle_json["report"]["entries"], 0);
    assert_eq!(idle_json["next_cursor"], "chg-2");

    // 3. Subsequent resume observes redacted event
    let second = invoke(&[
        "changes",
        cfg.to_str().unwrap(),
        prev_path.to_str().unwrap(),
    ]);
    assert!(second.status.success());
    let second_json: Value = serde_json::from_slice(&second.stdout).unwrap();
    assert_eq!(second_json["report"]["redacted"], 1);
    assert_eq!(second_json["next_cursor"], "chg-3");
    assert_eq!(second_json["changes"][0]["event_json"], ev2_redacted);

    let reqs = handle.join().unwrap();
    assert!(!reqs[0].contains("changes-secret-tok"));
    assert!(
        reqs[1]
            .to_ascii_lowercase()
            .contains("authorization: bearer changes-secret-tok")
    );
    assert!(reqs[2].contains("GET /changes?after=chg-1 "));
    assert!(reqs[4].contains("GET /changes?after=chg-2 "));
    assert!(reqs[6].contains("GET /changes?after=chg-2 "));
}

#[test]
fn failure_paths_classify_honestly_and_never_echo_secrets() {
    let world = "civ:err";
    let token = "tok-secret-changes";

    // Unsupported discovery (missing events.changes capability)
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let origin = format!("http://{}", listener.local_addr().unwrap());
    let disc = discovery(&origin, world, false);
    let h = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut buf = [0u8; 4096];
        let _ = stream.read(&mut buf);
        let head = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            disc.body.len()
        );
        stream.write_all(head.as_bytes()).unwrap();
        stream.write_all(disc.body.as_bytes()).unwrap();
    });
    let make_cfg = |orig: String, max_pages: usize| Config {
        origin: orig,
        token: token.to_owned(),
        world: world.to_owned(),
        traversal: Traversal::All,
        budgets: Budgets {
            max_pages,
            ..Budgets::default()
        },
        prefix_validation: false,
    };
    let cfg = make_cfg(origin.clone(), Budgets::default().max_pages);
    assert_eq!(
        read_changes(&cfg, None).unwrap_err(),
        Error::ChangesUnsupported
    );
    h.join().unwrap();

    // HTTP status classifications (400, 401, 403, 410, 429) + Cache-Control + CredentialReflection + Tombstone non-empty body
    for (reply, expected) in [
        (HttpReply::problem(400, "invalid_cursor"), Error::InvalidCursor),
        (HttpReply::problem(401, "authentication_required"), Error::Authentication),
        (HttpReply::problem(403, "forbidden"), Error::Forbidden),
        (HttpReply::problem(410, "cursor_expired"), Error::CursorExpired),
        (HttpReply::problem(429, "cursor_capacity"), Error::CursorCapacity),
        (
            HttpReply {
                status: 200,
                content_type: "application/json",
                cache_control: None,
                body: json!({"protocol_version":"0.1-draft","type":"change_page","world":world,"changes":[],"next_cursor":"c1","has_more":false}).to_string(),
            },
            Error::CacheControl,
        ),
        (
            HttpReply::json(
                json!({"protocol_version":"0.1-draft","type":"change_page","world":world,"changes":[],"next_cursor":token,"has_more":false}).to_string(),
            ),
            Error::CredentialReflection,
        ),
        (
            HttpReply::json(
                json!({
                    "protocol_version":"0.1-draft",
                    "type":"change_page",
                    "world":world,
                    "changes":[{
                        "change":"withdrawn",
                        "changed_at":"2026-12-01T00:05:00Z",
                        "event":{"protocol_version":"0.1-draft","type":"event","id":"event:x","world":world,"sequence":1,"timestamp":"2026-12-01T00:00:00Z","kind":"artifact.withdrawn","actor":"agent:a","body":{"leak":"not_empty"}}
                    }],
                    "next_cursor":"c2",
                    "has_more":false
                })
                .to_string(),
            ),
            Error::InvalidChangePage,
        ),
    ] {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let o = format!("http://{}", listener.local_addr().unwrap());
        let disc = discovery(&o, world, true);
        let (_, handle) = {
            let h = std::thread::spawn(move || {
                for r in [disc, reply] {
                    let (mut stream, _) = listener.accept().unwrap();
                    let mut buf = [0u8; 4096];
                    let _ = stream.read(&mut buf);
                    let cc = r.cache_control.map(|v| format!("Cache-Control: {v}\r\n")).unwrap_or_default();
                    let head = format!(
                        "HTTP/1.1 {} X\r\nContent-Type: {}\r\n{cc}Content-Length: {}\r\nConnection: close\r\n\r\n",
                        r.status, r.content_type, r.body.len()
                    );
                    stream.write_all(head.as_bytes()).unwrap();
                    stream.write_all(r.body.as_bytes()).unwrap();
                }
            });
            (o.clone(), h)
        };
        let c = make_cfg(o, Budgets::default().max_pages);
        assert_eq!(read_changes(&c, None).unwrap_err(), expected);
        handle.join().unwrap();
    }

    // Resume validation fails offline before network
    assert_eq!(
        resume_changes(&cfg, r#"{"world":"other","next_cursor":"c1"}"#).unwrap_err(),
        Error::InvalidResume
    );
    assert_eq!(
        resume_changes(
            &cfg,
            &format!(r#"{{"world":"{world}","next_cursor":"{token}"}}"#)
        )
        .unwrap_err(),
        Error::InvalidResume
    );

    // CursorConflict when repeated cursor appears with has_more=true
    let (conflict_origin, conflict_handle) = serve_sequence(|o| {
        vec![
            discovery(o, world, true),
            HttpReply::json(
                json!({"protocol_version":"0.1-draft","type":"change_page","world":world,"changes":[],"next_cursor":"same-c","has_more":true})
                    .to_string(),
            ),
            HttpReply::json(
                json!({"protocol_version":"0.1-draft","type":"change_page","world":world,"changes":[],"next_cursor":"same-c","has_more":true})
                    .to_string(),
            ),
        ]
    });
    let conflict_cfg = make_cfg(conflict_origin, Budgets::default().max_pages);
    assert_eq!(
        read_changes(&conflict_cfg, None).unwrap_err(),
        Error::CursorConflict
    );
    conflict_handle.join().unwrap();

    // PageLimit when max_pages is exhausted while has_more=true
    let (limit_origin, limit_handle) = serve_sequence(|o| {
        vec![
            discovery(o, world, true),
            HttpReply::json(
                json!({"protocol_version":"0.1-draft","type":"change_page","world":world,"changes":[],"next_cursor":"c-page-1","has_more":true})
                    .to_string(),
            ),
        ]
    });
    let limit_cfg = make_cfg(limit_origin, 1);
    assert_eq!(
        read_changes(&limit_cfg, None).unwrap_err(),
        Error::PageLimit
    );
    limit_handle.join().unwrap();
}
