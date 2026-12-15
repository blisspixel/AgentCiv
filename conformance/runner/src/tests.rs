use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use reqwest::StatusCode;
use reqwest::Url;
use reqwest::blocking::Client;

use super::*;
use super::{
    COLLABORATION_CASES, CollaborationInput, CollaborationRun, Party, RecordedRevision,
    addressed_reader_can_see, artifact_submission, collaboration_advertised, foreign_withdrawal,
    foreign_withdrawal_status, other_chain, run_collaboration_cases,
};

#[derive(Clone, Copy)]
enum Mode {
    Valid,
    BadAuth,
    BadChallenge,
    BadProblem,
    MissingNoStore,
    BadOrigin,
    Redirect,
}

fn mock_host(mode: Mode) -> (String, JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let discovery = format!("http://{address}/.well-known/agentciv");
    let handle = thread::spawn(move || {
        let requests = match mode {
            Mode::Valid
            | Mode::BadAuth
            | Mode::BadChallenge
            | Mode::BadProblem
            | Mode::MissingNoStore => 3,
            Mode::BadOrigin | Mode::Redirect => 1,
        };
        for _ in 0..requests {
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(3)))
                .unwrap();
            let mut request = Vec::new();
            let mut buffer = [0_u8; 2048];
            loop {
                let n = stream.read(&mut buffer).unwrap();
                assert!(n > 0);
                request.extend_from_slice(&buffer[..n]);
                if request.windows(4).any(|part| part == b"\r\n\r\n") {
                    break;
                }
            }
            let header_end = request
                .windows(4)
                .position(|part| part == b"\r\n\r\n")
                .unwrap()
                + 4;
            let headers = String::from_utf8_lossy(&request[..header_end]);
            let body_length = headers
                .lines()
                .find_map(|line| {
                    line.to_ascii_lowercase()
                        .strip_prefix("content-length: ")
                        .and_then(|length| length.parse::<usize>().ok())
                })
                .unwrap_or(0);
            while request.len() - header_end < body_length {
                let n = stream.read(&mut buffer).unwrap();
                assert!(n > 0);
                request.extend_from_slice(&buffer[..n]);
            }
            let request = String::from_utf8_lossy(&request);
            assert!(!request.to_ascii_lowercase().contains("authorization:"));
            if request.starts_with("POST /submit ") {
                let submitted: Value =
                    serde_json::from_slice(&request.as_bytes()[header_end..][..body_length])
                        .unwrap();
                assert_eq!(submitted["world"], "civ:test");
                assert_eq!(submitted["type"], "message");
            }
            let (status, media_type, headers, body) = if request.starts_with("GET /.well-known/") {
                if matches!(mode, Mode::Redirect) {
                    (
                        "302 Found",
                        "text/plain",
                        "Location: https://example.invalid/\r\n",
                        String::new(),
                    )
                } else {
                    let origin = if matches!(mode, Mode::BadOrigin) {
                        "https://elsewhere.example".to_owned()
                    } else {
                        format!("http://{address}")
                    };
                    let world = json!({
                        "protocol_version": "0.1-draft",
                        "profile": "http-commons/0.1-draft",
                        "type": "world",
                        "id": "civ:test",
                        "capabilities": ["events.read", "messages.submit"],
                        "endpoints": {
                            "events": format!("{origin}/events"),
                            "submit": format!("{origin}/submit")
                        },
                        "history": {"visibility": "addressed", "retention_seconds": 86400},
                        "authentication": {"events": "bearer", "submit": "bearer"},
                        "limits": {"max_payload_bytes": 4096}
                    });
                    ("200 OK", "application/json", "", world.to_string())
                }
            } else if request.starts_with("GET /events ") && matches!(mode, Mode::BadAuth) {
                ("200 OK", "application/json", "", "{}".to_owned())
            } else {
                assert!(
                    request.starts_with("GET /events ") || request.starts_with("POST /submit ")
                );
                let status = if matches!(mode, Mode::BadProblem) {
                    200
                } else {
                    401
                };
                let problem = json!({
                    "type": "https://agentciv.io/problems/authentication-required",
                    "title": "Authentication required",
                    "status": status,
                    "code": "authentication_required"
                });
                (
                    "401 Unauthorized",
                    "application/problem+json",
                    match mode {
                        Mode::BadChallenge => {
                            "WWW-Authenticate: Basic\r\nCache-Control: no-store\r\n"
                        }
                        Mode::MissingNoStore => "WWW-Authenticate: Bearer\r\n",
                        _ => "WWW-Authenticate: Bearer\r\nCache-Control: no-store\r\n",
                    },
                    problem.to_string(),
                )
            };
            let response = format!(
                "HTTP/1.1 {status}\r\nContent-Type: {media_type}\r\nContent-Length: {}\r\n{headers}Connection: close\r\n\r\n{body}",
                body.len()
            );
            stream.write_all(response.as_bytes()).unwrap();
        }
    });
    (discovery, handle)
}

#[derive(Clone, Copy)]
enum AuthorizedMode {
    Valid,
    MissingNoStore,
    ChangedRetry,
    WrongEvent,
}

fn read_request(stream: &mut TcpStream) -> (String, Option<Value>) {
    stream
        .set_read_timeout(Some(Duration::from_secs(3)))
        .unwrap();
    let mut request = Vec::new();
    let mut buffer = [0_u8; 2048];
    let header_end = loop {
        let n = stream.read(&mut buffer).unwrap();
        assert!(n > 0);
        request.extend_from_slice(&buffer[..n]);
        if let Some(end) = request.windows(4).position(|part| part == b"\r\n\r\n") {
            break end + 4;
        }
    };
    let headers = String::from_utf8(request[..header_end].to_vec()).unwrap();
    let body_length = headers
        .lines()
        .find_map(|line| {
            line.to_ascii_lowercase()
                .strip_prefix("content-length: ")
                .and_then(|length| length.parse::<usize>().ok())
        })
        .unwrap_or(0);
    while request.len() - header_end < body_length {
        let n = stream.read(&mut buffer).unwrap();
        assert!(n > 0);
        request.extend_from_slice(&buffer[..n]);
    }
    let body = if body_length == 0 {
        None
    } else {
        Some(serde_json::from_slice(&request[header_end..header_end + body_length]).unwrap())
    };
    (headers, body)
}

pub(super) fn write_response(
    stream: &mut TcpStream,
    status: &str,
    media_type: &str,
    extra_headers: &str,
    body: &Value,
) {
    let body = body.to_string();
    let response = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {media_type}\r\nContent-Length: {}\r\n{extra_headers}Connection: close\r\n\r\n{body}",
        body.len()
    );
    stream.write_all(response.as_bytes()).unwrap();
}

fn authorized_mock_host(mode: AuthorizedMode) -> (String, JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let discovery = format!("http://{address}/.well-known/agentciv");
    let handle = thread::spawn(move || {
        let requests = if matches!(mode, AuthorizedMode::MissingNoStore) {
            4
        } else {
            8
        };
        let mut submitted = None;
        for step in 0..requests {
            let (mut stream, _) = listener.accept().unwrap();
            let (headers, body) = read_request(&mut stream);
            let lower = headers.to_ascii_lowercase();
            if step < 3 {
                assert!(!lower.contains("authorization:"));
            } else {
                assert!(lower.contains("authorization: bearer test-token\r\n"));
            }
            let no_store = "Cache-Control: no-store\r\n";
            match step {
                0 => {
                    assert!(headers.starts_with("GET /.well-known/agentciv "));
                    write_response(
                        &mut stream,
                        "200 OK",
                        "application/json",
                        "",
                        &json!({
                            "protocol_version": "0.1-draft",
                            "profile": "http-commons/0.1-draft",
                            "type": "world",
                            "id": "civ:test",
                            "capabilities": ["events.read", "messages.submit"],
                            "endpoints": {
                                "events": format!("http://{address}/events"),
                                "submit": format!("http://{address}/submit")
                            },
                            "history": {"visibility": "addressed", "retention_seconds": 86400},
                            "authentication": {"events": "bearer", "submit": "bearer"},
                            "limits": {"max_payload_bytes": 4096}
                        }),
                    );
                }
                1 | 2 => {
                    assert!(
                        headers.starts_with("GET /events ") || headers.starts_with("POST /submit ")
                    );
                    write_response(
                        &mut stream,
                        "401 Unauthorized",
                        "application/problem+json",
                        "WWW-Authenticate: Bearer\r\nCache-Control: no-store\r\n",
                        &json!({
                            "type": "https://agentciv.io/problems/authentication-required",
                            "title": "Authentication required",
                            "status": 401,
                            "code": "authentication_required"
                        }),
                    );
                }
                3 => {
                    assert!(headers.starts_with("GET /events "));
                    write_response(
                        &mut stream,
                        "200 OK",
                        "application/json",
                        if matches!(mode, AuthorizedMode::MissingNoStore) {
                            ""
                        } else {
                            no_store
                        },
                        &json!({
                            "protocol_version": "0.1-draft",
                            "type": "event_page",
                            "world": "civ:test",
                            "events": [],
                            "next_cursor": "cursor:start",
                            "has_more": false
                        }),
                    );
                }
                4 | 5 => {
                    assert!(headers.starts_with("POST /submit "));
                    let message = body.unwrap();
                    assert_eq!(message["from"], "agent:tester");
                    if step == 4 {
                        submitted = Some(message);
                    } else {
                        assert_eq!(submitted.as_ref().unwrap(), &message);
                    }
                    write_response(
                        &mut stream,
                        "200 OK",
                        "application/json",
                        no_store,
                        &json!({
                            "protocol_version": "0.1-draft",
                            "type": "receipt",
                            "world": "civ:test",
                            "record_id": "message:conformance-roundtrip",
                            "event_id": if step == 5 && matches!(mode, AuthorizedMode::ChangedRetry) {
                                "event:2"
                            } else {
                                "event:1"
                            },
                            "sequence": 1,
                            "status": "recorded"
                        }),
                    );
                }
                6 => {
                    assert!(headers.starts_with("POST /submit "));
                    assert_ne!(submitted.as_ref().unwrap(), &body.unwrap());
                    write_response(
                        &mut stream,
                        "409 Conflict",
                        "application/problem+json",
                        no_store,
                        &json!({
                            "type": "https://agentciv.io/problems/id-conflict",
                            "title": "ID conflict",
                            "status": 409,
                            "code": "id_conflict"
                        }),
                    );
                }
                7 => {
                    assert!(headers.starts_with("GET /events?after=cursor%3Astart "));
                    let mut message = submitted.as_ref().unwrap().clone();
                    if matches!(mode, AuthorizedMode::WrongEvent) {
                        message["conformance_probe"]["preserve"] = json!(false);
                    }
                    write_response(
                        &mut stream,
                        "200 OK",
                        "application/json",
                        no_store,
                        &json!({
                            "protocol_version": "0.1-draft",
                            "type": "event_page",
                            "world": "civ:test",
                            "events": [{
                                "protocol_version": "0.1-draft",
                                "type": "event",
                                "id": "event:1",
                                "world": "civ:test",
                                "sequence": 1,
                                "timestamp": "2026-09-28T18:00:00Z",
                                "kind": "message.recorded",
                                "actor": "agent:tester",
                                "body": {"message": message}
                            }],
                            "next_cursor": "cursor:end",
                            "has_more": false
                        }),
                    );
                }
                _ => unreachable!(),
            }
        }
    });
    (discovery, handle)
}

#[test]
fn baseline_passes_against_mock_host() {
    let (url, host) = mock_host(Mode::Valid);
    let report = run(&url);
    host.join().unwrap();
    assert!(report.passed(), "{}", report.to_json());
    assert_eq!(report.to_json()["summary"]["passed"], 5);
}

#[test]
fn credential_reflections_fail_and_withhold_original_evidence() {
    for secret in ["private-token", "quoted\"token", "line\ntoken"] {
        let mut case = Case::passed("probe");
        case.evidence = Some(json!({"response":{"optional":secret}}));
        let mut report = Report {
            scope: "credentialed-extended",
            cases: vec![case],
        };
        redact(&mut report, &[secret, ""]);
        assert!(!report.passed());
        assert!(report.cases[0].evidence.is_none());
        assert_eq!(
            report.cases[0].detail,
            "Evidence withheld because a host reflected a credential"
        );
        assert!(!report.to_json().to_string().contains(secret));

        // Reflecting a credential in detail also fails an otherwise passing case.
        let mut detail_case = Case::passed("detail-probe");
        detail_case.detail = format!("leaked {secret}");
        let mut detail_report = Report {
            scope: "credentialed-extended",
            cases: vec![detail_case],
        };
        redact(&mut detail_report, &[secret]);
        assert!(!detail_report.passed());
        assert!(!detail_report.to_json().to_string().contains(secret));
    }
    assert!(header_has_no_store("private, no-store"));
    assert!(header_has_no_store("ext=\"a, b\", NO-STORE"));
    assert!(!header_has_no_store("ext=\"a, no-store\""));
    assert!(!header_has_no_store("ext=\"unterminated, no-store"));
}

#[test]
fn bad_auth_response_is_reported() {
    let (url, host) = mock_host(Mode::BadAuth);
    let report = run(&url);
    host.join().unwrap();
    assert!(!report.passed());
    assert_eq!(report.to_json()["summary"]["failed"], 1);
    assert_eq!(report.cases[3].id, "events.authentication");
    assert_eq!(report.cases[3].status, CaseStatus::Failed);
}

#[test]
fn missing_bearer_challenge_is_reported() {
    let (url, host) = mock_host(Mode::BadChallenge);
    let report = run(&url);
    host.join().unwrap();
    assert_eq!(report.cases[3].status, CaseStatus::Failed);
    assert!(report.cases[3].detail.contains("bearer challenge"));
}

#[test]
fn missing_no_store_on_unauthorized_response_is_reported() {
    let (url, host) = mock_host(Mode::MissingNoStore);
    let report = run(&url);
    host.join().unwrap();
    assert_eq!(report.cases[3].status, CaseStatus::Failed);
    assert!(report.cases[3].detail.contains("no-store"));
}

#[test]
fn invalid_problem_is_reported() {
    let (url, host) = mock_host(Mode::BadProblem);
    let report = run(&url);
    host.join().unwrap();
    assert_eq!(report.cases[3].status, CaseStatus::Failed);
    assert!(report.cases[3].detail.contains("schema"));
}

#[test]
fn foreign_endpoint_is_not_contacted() {
    let (url, host) = mock_host(Mode::BadOrigin);
    let report = run(&url);
    host.join().unwrap();
    assert_eq!(report.cases[2].status, CaseStatus::Failed);
    assert_eq!(report.to_json()["summary"]["skipped"], 2);
}

#[test]
fn discovery_redirect_is_not_followed() {
    let (url, host) = mock_host(Mode::Redirect);
    let report = run(&url);
    host.join().unwrap();
    assert_eq!(report.cases[1].status, CaseStatus::Failed);
}

#[test]
fn only_loopback_http_is_allowed() {
    for url in [
        "http://example.com/world",
        "file:///tmp/world",
        "https://user:secret@example.com/world",
        "https://example.com/world#fragment",
        "https://example.com/world",
    ] {
        let report = run(url);
        assert_eq!(report.cases[0].status, CaseStatus::Failed, "{url}");
        assert_eq!(report.to_json()["summary"]["skipped"], 4);
    }
}

#[test]
fn authorized_roundtrip_checks_receipt_retry_conflict_and_event() {
    let (url, host) = authorized_mock_host(AuthorizedMode::Valid);
    let report = run_authenticated(&url, "agent:tester", "test-token");
    host.join().unwrap();
    assert!(report.passed(), "{}", report.to_json());
    assert_eq!(report.to_json()["runner_scope"], "credentialed-smoke");
    assert_eq!(report.to_json()["summary"]["passed"], 10);
    assert!(!report.to_json().to_string().contains("test-token"));
}

#[test]
fn authorized_read_requires_no_store_before_mutating_world() {
    let (url, host) = authorized_mock_host(AuthorizedMode::MissingNoStore);
    let report = run_authenticated(&url, "agent:tester", "test-token");
    host.join().unwrap();
    assert_eq!(report.cases[5].id, "events.authorized");
    assert_eq!(report.cases[5].status, CaseStatus::Failed);
    assert_eq!(report.to_json()["summary"]["skipped"], 4);
}

#[test]
fn changed_retry_receipt_is_reported() {
    let (url, host) = authorized_mock_host(AuthorizedMode::ChangedRetry);
    let report = run_authenticated(&url, "agent:tester", "test-token");
    host.join().unwrap();
    assert_eq!(report.cases[7].id, "submit.retry");
    assert_eq!(report.cases[7].status, CaseStatus::Failed);
    assert_eq!(report.cases[9].status, CaseStatus::Passed);
}

#[test]
fn altered_recorded_message_is_reported() {
    let (url, host) = authorized_mock_host(AuthorizedMode::WrongEvent);
    let report = run_authenticated(&url, "agent:tester", "test-token");
    host.join().unwrap();
    assert_eq!(report.cases[9].id, "events.recorded");
    assert_eq!(report.cases[9].status, CaseStatus::Failed);
}

#[test]
fn empty_credential_is_rejected_without_contacting_a_host() {
    let report = run_authenticated("http://127.0.0.1:1", "agent:tester", "");
    assert_eq!(report.cases[0].id, "credential.input");
    assert_eq!(report.cases[0].status, CaseStatus::Failed);
    let extended = run_extended(
        "http://127.0.0.1:1",
        "agent:writer",
        "token",
        "agent:writer",
        "other",
    );
    assert_eq!(extended.scope, "credentialed-extended");
    assert_eq!(extended.cases[0].id, "credential.input");
    assert_eq!(extended.cases[0].status, CaseStatus::Failed);
}

#[test]
fn invalid_peer_is_rejected_without_contacting_a_host() {
    for peer in [
        Some(("agent:writer", "peer-token")),
        Some(("agent:reader", "peer-token")),
        Some(("agent:peer", "writer-token")),
        Some(("agent:peer", "reader-token")),
        Some(("", "peer-token")),
        Some(("agent:peer", "")),
    ] {
        let report = run_extended_with_peer(
            "http://127.0.0.1:1",
            "agent:writer",
            "writer-token",
            "agent:reader",
            "reader-token",
            peer,
        );
        assert_eq!(report.cases[0].id, "credential.input", "{peer:?}");
        assert_eq!(report.cases[0].status, CaseStatus::Failed);
        assert!(!report.passed());
    }
}

#[test]
fn optional_collaboration_skip_does_not_fail_the_report() {
    let mut cases = vec![Case::passed("events.authorized")];
    cases.extend(
        COLLABORATION_CASES
            .into_iter()
            .map(|id| Case::skipped_optional(id, "host does not advertise collaboration.submit")),
    );
    let report = Report {
        cases,
        scope: "credentialed-extended",
    };
    assert!(report.passed());
    let json = report.to_json();
    assert_eq!(json["summary"]["passed"], 1);
    assert_eq!(json["summary"]["skipped"], COLLABORATION_CASES.len());
    assert_eq!(json["summary"]["failed"], 0);
    assert_eq!(json["cases"][1]["required"], false);
    let required_skip = Report {
        cases: vec![Case::skipped(
            "events.pagination",
            "writer event page was unreadable",
        )],
        scope: "credentialed-extended",
    };
    assert!(!required_skip.passed());
    assert_eq!(required_skip.to_json()["cases"][0]["required"], true);
}

fn collaboration_input<'a>(
    client: &'a Client,
    world: &'a Value,
    events: &'a Url,
    discovery: &'a Url,
) -> CollaborationInput<'a> {
    CollaborationInput {
        client,
        world,
        events,
        discovery,
        writer: Party {
            principal: "agent:writer",
            token: "writer-token",
        },
        reader: Party {
            principal: "agent:reader",
            token: "reader-token",
        },
        peer: None,
    }
}

#[test]
fn absent_collaboration_capability_skips_without_requests() {
    let client = Client::builder()
        .timeout(Duration::from_millis(200))
        .build()
        .unwrap();
    let events = Url::parse("http://127.0.0.1:1/events").unwrap();
    let discovery = Url::parse("http://127.0.0.1:1/.well-known/agentciv").unwrap();
    let absent = json!({
        "capabilities": ["events.read", "messages.submit"],
        "history": {"visibility": "members"}
    });
    let mut cases = Vec::new();
    run_collaboration_cases(
        &collaboration_input(&client, &absent, &events, &discovery),
        &mut cases,
    );
    assert_eq!(cases.len(), COLLABORATION_CASES.len());
    assert!(cases.iter().all(|case| {
        case.status == CaseStatus::Skipped
            && !case.required
            && case.detail == "host does not advertise collaboration.submit"
    }));
    assert!(!collaboration_advertised(&json!("collaboration.submit")));

    // Independent world/discovery checks still run when collaboration.submit is omitted.
    let mut doc_cases = Vec::new();
    run_world_document_cases(
        &collaboration_input(&client, &absent, &events, &discovery),
        &mut doc_cases,
    );
    assert!(
        doc_cases
            .iter()
            .any(|case| case.id == ROOM_KEY_HISTORY_CASES[0] && case.status == CaseStatus::Skipped)
    );
    let broken_charter = json!({
        "id": "civ:test",
        "capabilities": ["events.read", "messages.submit", "world.charter"],
        "endpoints": {},
        "history": {"visibility": "members"}
    });
    let mut broken_doc_cases = Vec::new();
    run_world_document_cases(
        &collaboration_input(&client, &broken_charter, &events, &discovery),
        &mut broken_doc_cases,
    );
    assert!(
        broken_doc_cases
            .iter()
            .any(|case| case.id == "charter.descriptor" && case.status == CaseStatus::Failed)
    );

    // Advertising a collaboration-dependent sub-capability without collaboration.submit fails.
    let orphaned = json!({
        "id": "civ:test",
        "capabilities": ["events.read", "messages.submit", "collaboration.commitments"],
        "history": {"visibility": "members"}
    });
    let mut orphan_cases = Vec::new();
    run_collaboration_cases(
        &collaboration_input(&client, &orphaned, &events, &discovery),
        &mut orphan_cases,
    );
    assert!(orphan_cases.iter().any(
        |case| case.id == "collaborate.missing_capability" && case.status == CaseStatus::Failed
    ));

    let unauthenticated = json!({
        "id": "civ:test",
        "capabilities": ["events.read", "messages.submit", "collaboration.submit"],
        "endpoints": {"collaborate": "http://127.0.0.1:1/collaborate"},
        "history": {"visibility": "members"},
        "authentication": {"collaborate": "basic"}
    });
    let mut cases = Vec::new();
    run_collaboration_cases(
        &collaboration_input(&client, &unauthenticated, &events, &discovery),
        &mut cases,
    );
    assert_eq!(cases[0].id, "collaborate.client_revision");
    assert_eq!(cases[0].status, CaseStatus::Failed);
    assert!(cases[0].detail.contains("bearer"));
    assert!(
        cases[1..]
            .iter()
            .all(|case| case.status == CaseStatus::Skipped && case.required)
    );

    let missing = json!({
        "id": "civ:test",
        "capabilities": ["collaboration.submit"],
        "endpoints": {},
        "history": {"visibility": "members"}
    });
    let mut cases = Vec::new();
    run_collaboration_cases(
        &collaboration_input(&client, &missing, &events, &discovery),
        &mut cases,
    );
    assert_eq!(cases[0].status, CaseStatus::Failed);
    assert!(cases[0].detail.contains("collaborate"));
    assert!(
        cases[1..]
            .iter()
            .all(|case| case.status == CaseStatus::Skipped && case.required)
    );
}

#[test]
fn collaboration_visibility_rules_follow_the_fixture_audience() {
    assert!(addressed_reader_can_see("members").unwrap());
    assert!(addressed_reader_can_see("addressed").unwrap());
    assert!(!addressed_reader_can_see("sender_only").unwrap());
    assert!(addressed_reader_can_see("public").is_err());
    assert_eq!(
        foreign_withdrawal_status("members").unwrap(),
        ("forbidden", StatusCode::FORBIDDEN)
    );
    assert_eq!(
        foreign_withdrawal_status("addressed").unwrap(),
        ("forbidden", StatusCode::FORBIDDEN)
    );
    assert_eq!(
        foreign_withdrawal_status("sender_only").unwrap(),
        ("unknown_target", StatusCode::UNPROCESSABLE_ENTITY)
    );
    assert!(foreign_withdrawal_status("public").is_err());
}

#[test]
fn advertised_collaboration_without_a_peer_leaves_the_peer_cases_untested() {
    let client = Client::builder()
        .timeout(Duration::from_millis(200))
        .build()
        .unwrap();
    let events = Url::parse("http://127.0.0.1:1/events").unwrap();
    let collaborate = Url::parse("http://127.0.0.1:1/collaborate").unwrap();
    let mut ctx = CollaborationRun {
        client: &client,
        world_id: "civ:test",
        visibility: "members",
        events: &events,
        collaborate,
        writer: Party {
            principal: "agent:writer",
            token: "writer-token",
        },
        reader: Party {
            principal: "agent:reader",
            token: "reader-token",
        },
        peer: None,
        audience: vec!["agent:reader".to_owned()],
    };
    let recorded = RecordedRevision {
        record: json!({}),
        bytes: Vec::new(),
        receipt: json!({"event_id": "event:1", "sequence": 1}),
        event_id: "event:1".to_owned(),
        timestamp: "2026-09-29T00:00:00Z".to_owned(),
    };
    assert_eq!(
        foreign_withdrawal(&ctx, &recorded).unwrap_err(),
        MISSING_PEER
    );
    assert_eq!(other_chain(&ctx, &recorded).unwrap_err(), MISSING_PEER);
    // A missing peer is a setup precondition: the case stays required and untested.
    let case = result_case("collaborate.other_chain", other_chain(&ctx, &recorded));
    assert_eq!(
        (case.status, case.required, case.detail.as_str()),
        (CaseStatus::Skipped, true, MISSING_PEER)
    );
    // Any other error stays a failure.
    let failed = result_case("collaborate.other_chain", Err("host refused".to_owned()));
    assert_eq!(failed.status, CaseStatus::Failed);

    // None of these sends a request: the unreachable endpoints would otherwise fail them.
    ctx.visibility = "addressed";
    let mut cases = Vec::new();
    adversarial::run_hidden_cases(&ctx, &mut cases);
    concurrent_revisions::run(&ctx, &mut cases);
    assert_eq!(cases.len(), 8);
    assert!(cases.iter().all(|case| case.status == CaseStatus::Skipped
        && case.required
        && case.detail == MISSING_PEER));
    let mut report = Report {
        cases,
        scope: "credentialed-extended",
    };
    assert_eq!(report.untested_without_peer(), 8);
    assert!(!report.passed());
    assert_eq!(report.to_json()["summary"]["failed"], 0);
    // An optional skip with the same detail is not counted, and neither is a failure.
    report.cases = vec![
        Case::skipped_optional("collaborate.other_chain", MISSING_PEER),
        Case::failed("collaborate.other_chain", MISSING_PEER),
    ];
    assert_eq!(report.untested_without_peer(), 0);
}

#[test]
fn collaboration_records_fit_the_profile_payload_floor() {
    let audience = vec!["agent:reader".to_owned(), "agent:peer".to_owned()];
    let mut record = artifact_submission(
        "civ:python-runner",
        "agent:abc123",
        &audience,
        "submission:conformance-revision",
        "artifact:conformance",
        "Keep the pages addressable.",
    );
    record["continuity_note"] = json!({
        "aim": "Leave work a later participant can resume or reject.",
        "resume_hint": "Read the objection before choosing."
    });
    record["conformance_probe"] = json!({"preserve": true});
    assert!(
        record.to_string().len() <= 1024,
        "{}",
        record.to_string().len()
    );
    let denied = artifact_submission(
        "civ:python-runner",
        "agent:reader",
        &audience,
        "submission:conformance-forbidden",
        "artifact:conformance-denied",
        "A reader cannot append.",
    );
    let absent = json!({
        "protocol_version": "0.1-draft",
        "type": "objection",
        "id": "submission:conformance-absent-revision",
        "world": "civ:python-runner",
        "from": "agent:abc123",
        "to": audience,
        "artifact_id": "artifact:conformance",
        "target_from": "agent:abc123",
        "revision": 2,
        "body": {"text": "Revision 2 was never assigned."}
    });
    let mut partial = artifact_submission(
        "civ:python-runner",
        "agent:abc123",
        &audience,
        "submission:conformance-partial-note",
        "artifact:conformance-rejected",
        "This record must not be stored.",
    );
    partial["continuity_note"] = json!({"aim": "Only half a note."});
    let cited = json!({
        "protocol_version": "0.1-draft",
        "type": "objection",
        "id": "submission:conformance-withdrawn-citation",
        "world": "civ:python-runner",
        "from": "agent:abc123",
        "to": audience,
        "artifact_id": "artifact:conformance",
        "target_from": "agent:abc123",
        "revision": 1,
        "body": {"text": "The withdrawn revision remains citable."}
    });
    assert!(denied.to_string().len() <= 1024);
    assert!(absent.to_string().len() <= 1024);
    assert!(partial.to_string().len() <= 1024);
    assert!(cited.to_string().len() <= 1024);
}

pub(super) fn read_raw(stream: &mut TcpStream) -> (String, Vec<u8>) {
    stream
        .set_read_timeout(Some(Duration::from_secs(3)))
        .unwrap();
    let mut request = Vec::new();
    let mut buffer = [0_u8; 2048];
    let header_end = loop {
        let n = stream.read(&mut buffer).unwrap();
        assert!(n > 0);
        request.extend_from_slice(&buffer[..n]);
        if let Some(end) = request.windows(4).position(|part| part == b"\r\n\r\n") {
            break end + 4;
        }
    };
    let headers = String::from_utf8(request[..header_end].to_vec()).unwrap();
    let body_length = headers
        .lines()
        .find_map(|line| {
            line.to_ascii_lowercase()
                .strip_prefix("content-length: ")
                .and_then(|length| length.parse::<usize>().ok())
        })
        .unwrap_or(0);
    while request.len() - header_end < body_length {
        let n = stream.read(&mut buffer).unwrap();
        assert!(n > 0);
        request.extend_from_slice(&buffer[..n]);
    }
    let body = request[header_end..header_end + body_length].to_vec();
    (headers, body)
}

fn query_after(target: &str) -> Option<String> {
    let (_, query) = target.split_once('?')?;
    for pair in query.split('&') {
        if let Some(value) = pair.strip_prefix("after=") {
            return Some(value.to_owned());
        }
        if pair == "after" {
            return Some(String::new());
        }
    }
    None
}

/// A host that rejects `application/json; charset=utf-8` and treats an empty
/// `after` as the start of history. Smoke must pass or the extended cases are
/// skipped. The twenty-first response is unreadable, which stops the runner
/// before pagination.
#[test]
fn charset_rejection_and_empty_cursor_fail() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let discovery = format!("http://{address}/.well-known/agentciv");
    let host = thread::spawn(move || {
        let mut submitted = None;
        let mut bare_reads = 0_u8;
        let no_store = "Cache-Control: no-store\r\n";
        for _ in 0..21 {
            let (mut stream, _) = listener.accept().unwrap();
            let (headers, body) = read_raw(&mut stream);
            let lower = headers.to_ascii_lowercase();
            let target = headers
                .lines()
                .next()
                .and_then(|line| line.split_whitespace().nth(1))
                .unwrap_or("");
            let authorized = lower.contains("authorization: bearer writer-token\r\n");
            if target.starts_with("/.well-known/agentciv") {
                write_response(
                    &mut stream,
                    "200 OK",
                    "application/json",
                    "",
                    &json!({
                        "protocol_version": "0.1-draft",
                        "profile": "http-commons/0.1-draft",
                        "type": "world",
                        "id": "civ:test",
                        "capabilities": ["events.read", "messages.submit"],
                        "endpoints": {
                            "events": format!("http://{address}/events"),
                            "submit": format!("http://{address}/submit")
                        },
                        "history": {"visibility": "addressed", "retention_seconds": 86400},
                        "authentication": {"events": "bearer", "submit": "bearer"},
                        "limits": {"max_payload_bytes": 1024}
                    }),
                );
                continue;
            }
            if !authorized {
                write_response(
                    &mut stream,
                    "401 Unauthorized",
                    "application/problem+json",
                    "WWW-Authenticate: Bearer\r\nCache-Control: no-store\r\n",
                    &json!({
                        "type": "https://agentciv.io/problems/authentication-required",
                        "title": "Authentication required",
                        "status": 401,
                        "code": "authentication_required"
                    }),
                );
                continue;
            }
            if lower.contains("content-type: application/json; charset=utf-8") {
                write_response(
                    &mut stream,
                    "415 Unsupported Media Type",
                    "application/problem+json",
                    no_store,
                    &json!({
                        "type": "https://agentciv.io/problems/unsupported-media-type",
                        "title": "JSON is required",
                        "status": 415,
                        "code": "unsupported_media_type"
                    }),
                );
                continue;
            }
            if target.starts_with("/events") {
                match query_after(target) {
                    Some(value) if value.is_empty() => write_response(
                        &mut stream,
                        "200 OK",
                        "application/json",
                        no_store,
                        &json!({
                            "protocol_version": "0.1-draft",
                            "type": "event_page",
                            "world": "civ:test",
                            "events": [],
                            "next_cursor": "cursor:empty",
                            "has_more": false
                        }),
                    ),
                    Some(value) if value == "cursor%3Astart" || value == "cursor:start" => {
                        write_response(
                            &mut stream,
                            "200 OK",
                            "application/json",
                            no_store,
                            &json!({
                                "protocol_version": "0.1-draft",
                                "type": "event_page",
                                "world": "civ:test",
                                "events": [{
                                    "protocol_version": "0.1-draft",
                                    "type": "event",
                                    "id": "event:1",
                                    "world": "civ:test",
                                    "sequence": 1,
                                    "timestamp": "2026-09-28T18:00:00Z",
                                    "kind": "message.recorded",
                                    "actor": "agent:writer",
                                    "body": {"message": submitted.clone().unwrap()}
                                }],
                                "next_cursor": "cursor:end",
                                "has_more": false
                            }),
                        );
                    }
                    Some(_) => write_response(
                        &mut stream,
                        "400 Bad Request",
                        "application/problem+json",
                        no_store,
                        &json!({
                            "type": "https://agentciv.io/problems/invalid-cursor",
                            "title": "Cursor is malformed",
                            "status": 400,
                            "code": "invalid_cursor"
                        }),
                    ),
                    None => {
                        bare_reads += 1;
                        if bare_reads == 1 {
                            write_response(
                                &mut stream,
                                "200 OK",
                                "application/json",
                                no_store,
                                &json!({
                                    "protocol_version": "0.1-draft",
                                    "type": "event_page",
                                    "world": "civ:test",
                                    "events": [],
                                    "next_cursor": "cursor:start",
                                    "has_more": false
                                }),
                            );
                        } else {
                            write_response(
                                &mut stream,
                                "500 Internal Server Error",
                                "application/problem+json",
                                no_store,
                                &json!({
                                    "type": "https://agentciv.io/problems/storage-failed",
                                    "title": "Events could not be read",
                                    "status": 500,
                                    "code": "storage_failed"
                                }),
                            );
                        }
                    }
                }
                continue;
            }
            let parsed = serde_json::from_slice::<Value>(&body).ok();
            match (&submitted, parsed) {
                (None, Some(message)) => {
                    submitted = Some(message);
                    write_response(
                        &mut stream,
                        "200 OK",
                        "application/json",
                        no_store,
                        &json!({
                            "protocol_version": "0.1-draft",
                            "type": "receipt",
                            "world": "civ:test",
                            "record_id": "message:conformance-roundtrip",
                            "event_id": "event:1",
                            "sequence": 1,
                            "status": "recorded"
                        }),
                    );
                }
                (Some(saved), Some(message)) if saved == &message => write_response(
                    &mut stream,
                    "200 OK",
                    "application/json",
                    no_store,
                    &json!({
                        "protocol_version": "0.1-draft",
                        "type": "receipt",
                        "world": "civ:test",
                        "record_id": "message:conformance-roundtrip",
                        "event_id": "event:1",
                        "sequence": 1,
                        "status": "recorded"
                    }),
                ),
                (Some(_), Some(_)) => write_response(
                    &mut stream,
                    "409 Conflict",
                    "application/problem+json",
                    no_store,
                    &json!({
                        "type": "https://agentciv.io/problems/id-conflict",
                        "title": "ID conflict",
                        "status": 409,
                        "code": "id_conflict"
                    }),
                ),
                _ => write_response(
                    &mut stream,
                    "500 Internal Server Error",
                    "application/problem+json",
                    no_store,
                    &json!({
                        "type": "https://agentciv.io/problems/storage-failed",
                        "title": "The message was not recorded",
                        "status": 500,
                        "code": "storage_failed"
                    }),
                ),
            }
        }
    });
    let report = run_extended(
        &discovery,
        "agent:writer",
        "writer-token",
        "agent:reader",
        "reader-token",
    );
    host.join().unwrap();
    let charset = report
        .cases
        .iter()
        .find(|case| case.id == "submit.json_charset")
        .expect("charset case");
    assert_eq!(charset.status, CaseStatus::Failed);
    assert!(
        charset.detail.contains("415"),
        "charset detail: {}",
        charset.detail
    );
    let empty = report
        .cases
        .iter()
        .find(|case| case.id == "events.empty_cursor")
        .expect("empty cursor case");
    assert_eq!(empty.status, CaseStatus::Failed);
    assert!(
        empty.detail.contains("got 200"),
        "empty cursor detail: {}",
        empty.detail
    );
    assert!(
        report
            .cases
            .iter()
            .any(|case| case.id == "events.pagination" && case.status == CaseStatus::Skipped),
        "{report:?}"
    );
}

#[test]
fn complete_history_accepts_zero_start_and_rejects_cross_page_repeats_and_decreases() {
    for (first_sequence, second_sequence, duplicate_id, expected_error) in [
        (0, 1, false, false),
        (0, 0, false, true),
        (2, 1, false, true),
        (0, 1, true, true),
    ] {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let worker = thread::spawn(move || {
            for (index, sequence) in [first_sequence, second_sequence].into_iter().enumerate() {
                let (mut stream, _) = listener.accept().unwrap();
                let (headers, _) = read_raw(&mut stream);
                assert!(headers.starts_with("GET /events"));
                let id = if index == 0 || duplicate_id {
                    "event:first"
                } else {
                    "event:second"
                };
                let page = json!({"protocol_version":"0.1-draft","type":"event_page","world":"civ:test","events":[{"protocol_version":"0.1-draft","type":"event","id":id,"world":"civ:test","sequence":sequence,"timestamp":"2026-09-30T00:00:00Z","kind":"example.recorded","body":{}}],"next_cursor":format!("cursor:{index}"),"has_more":index==0});
                write_response(
                    &mut stream,
                    "200 OK",
                    "application/json",
                    "Cache-Control: no-store\r\n",
                    &page,
                );
            }
        });
        let events = Url::parse(&format!("http://{address}/events")).unwrap();
        let result = read_complete_history(&Client::new(), &events, "civ:test", "writer-token");
        worker.join().unwrap();
        assert_eq!(result.is_err(), expected_error, "{result:?}");
        if let Ok(events) = result {
            assert_eq!(events[0]["sequence"], 0);
            assert_eq!(events.len(), 2);
        }
    }
}

#[test]
fn conditional_submit_skips_cleanly_when_capability_absent() {
    let client = Client::new();
    let events = Url::parse("http://127.0.0.1:1/events").unwrap();
    let collaborate = Url::parse("http://127.0.0.1:1/collaborate").unwrap();
    let submit = Url::parse("http://127.0.0.1:1/submit").unwrap();
    let world = json!({
        "capabilities": ["events.read", "messages.submit", "collaboration.submit", "events.prefix.validate"]
    });
    let ctx = CollaborationRun {
        client: &client,
        world_id: "civ:test",
        visibility: "addressed",
        events: &events,
        collaborate,
        writer: Party {
            principal: "agent:writer",
            token: "writer-token",
        },
        reader: Party {
            principal: "agent:reader",
            token: "reader-token",
        },
        peer: None,
        audience: vec!["agent:reader".to_owned()],
    };
    let mut cases = Vec::new();
    conditional_submit::run(&world, &ctx, &submit, &mut cases);
    assert_eq!(cases.len(), 7);
    assert!(
        cases
            .iter()
            .all(|case| case.status == CaseStatus::Skipped && !case.required)
    );
    let report = Report {
        cases,
        scope: "credentialed-extended",
    };
    assert!(report.passed());
}

/// Group ids in the order of a ClientHello `key_share` extension (RFC 8446 section 4.2.8).
fn client_hello_key_share_groups(handshake: &[u8]) -> Vec<u16> {
    let be16 = |at: usize| usize::from(u16::from_be_bytes([handshake[at], handshake[at + 1]]));
    assert_eq!(handshake[0], 1, "not a ClientHello");
    // Handshake type and length, legacy_version, random.
    let mut at = 4 + 2 + 32;
    at += 1 + usize::from(handshake[at]);
    at += 2 + be16(at);
    at += 1 + usize::from(handshake[at]);
    let end = at + 2 + be16(at);
    at += 2;
    while at < end {
        let (kind, length) = (be16(at), be16(at + 2));
        if kind == 0x0033 {
            let shares = &handshake[at + 6..at + 4 + length];
            let mut groups = Vec::new();
            let mut index = 0;
            while index < shares.len() {
                groups.push(u16::from_be_bytes([shares[index], shares[index + 1]]));
                index +=
                    4 + usize::from(u16::from_be_bytes([shares[index + 2], shares[index + 3]]));
            }
            return groups;
        }
        at += 4 + length;
    }
    panic!("ClientHello has no key_share extension");
}

#[test]
fn https_client_sends_the_hybrid_key_share_first() {
    // A bare TCP listener records the first TLS record and closes, so no certificate is needed.
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(10)))
            .unwrap();
        let mut header = [0_u8; 5];
        stream.read_exact(&mut header).unwrap();
        let mut record = vec![0_u8; usize::from(u16::from_be_bytes([header[3], header[4]]))];
        stream.read_exact(&mut record).unwrap();
        (header[0], record)
    });
    let client = Client::builder()
        .timeout(Duration::from_secs(10))
        .no_proxy()
        .build()
        .unwrap();
    assert!(
        client
            .get(format!("https://127.0.0.1:{port}/"))
            .send()
            .is_err()
    );
    let (content_type, record) = server.join().unwrap();
    assert_eq!(content_type, 22, "first record is not a handshake");
    let groups = client_hello_key_share_groups(&record);
    // 0x11EC is X25519MLKEM768 (RFC 10024), then P-384 (0x0018) with rustls 0.23.49.
    assert_eq!(groups, [0x11ec, 0x0018], "{groups:04x?}");
    assert_eq!(
        rustls::crypto::aws_lc_rs::default_provider()
            .kx_groups
            .iter()
            .map(|group| group.name())
            .collect::<Vec<_>>(),
        [
            rustls::NamedGroup::X25519MLKEM768,
            rustls::NamedGroup::secp384r1,
            rustls::NamedGroup::X25519,
            rustls::NamedGroup::secp256r1,
        ]
    );
}

#[test]
fn wave4_security_hardening_regressions() {
    // 1. Duplicate JSON keys and invalid UTF-8 are rejected.
    assert!(parse_json_unique_bytes(br#"{"a":1,"a":2}"#).is_err());
    assert!(parse_json_unique_bytes(&[0xff, 0xfe]).is_err());
    assert_eq!(
        parse_json_unique_bytes(br#"{"a":1}"#).unwrap(),
        json!({"a": 1})
    );

    // 2. Credential reflection catches raw and JSON-escaped secrets and ignores empty strings.
    assert!(!contains_secret("normal body", &[""]));
    assert!(contains_secret("leak tok\"en here", &["tok\"en"]));
    assert!(contains_secret(
        r#"{"detail":"leak tok\"en"}"#,
        &["tok\"en"]
    ));

    // 3. Private checkpoint write and bounded regular-file read.
    let dir = std::env::temp_dir().join(format!(
        "agentciv-wave4-sec-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let ckpt = dir.join("ckpt.json");
    write_private_checkpoint(&ckpt, br#"{"ok":true}"#).unwrap();
    // Refuses overwrite of existing file.
    assert!(write_private_checkpoint(&ckpt, br#"{"ok":false}"#).is_err());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&ckpt).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600, "checkpoint mode was {mode:o}");
        let link = dir.join("link.json");
        std::os::unix::fs::symlink(&ckpt, &link).unwrap();
        assert!(read_bounded_checkpoint(&link).is_err());
    }
    assert!(read_bounded_checkpoint(&dir).is_err());
    assert_eq!(read_bounded_checkpoint(&ckpt).unwrap(), br#"{"ok":true}"#);
    let _ = std::fs::remove_dir_all(&dir);

    // 4. SigningSeeds::with_hybrid rejects 128-byte non-ASCII UTF-8 without panicking.
    let valid_ed = "11".repeat(32);
    let seeds = SigningSeeds::from_hex(&valid_ed, None).unwrap();
    let multi_byte_128 = "é".repeat(64);
    assert_eq!(multi_byte_128.len(), 128);
    assert!(seeds.with_hybrid(&multi_byte_128).is_err());

    // 5. signature::signed_get produces distinct OS-CSPRNG nonces on consecutive calls.
    let seeds = SigningSeeds::from_hex(&valid_ed, None).unwrap();
    let world = json!({
        "id": "civ:test",
        "authentication": {
            "signature": {
                "canonical_origin": "http://127.0.0.1:8080"
            }
        }
    });
    let url = Url::parse("http://127.0.0.1:8080/.well-known/agentciv-peers.json").unwrap();
    let h1 = signature::signed_get(&seeds, &world, &url).unwrap();
    let h2 = signature::signed_get(&seeds, &world, &url).unwrap();
    let n1 = h1
        .iter()
        .find(|(k, _)| *k == "X-AgentCiv-Nonce")
        .unwrap()
        .1
        .clone();
    let n2 = h2
        .iter()
        .find(|(k, _)| *k == "X-AgentCiv-Nonce")
        .unwrap()
        .1
        .clone();
    assert_ne!(n1, n2);

    // 6. Multi-challenge WWW-Authenticate header with quoted commas passes check_auth_response.
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let worker = thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let _ = read_raw(&mut stream);
        let body = json!({
            "type": "https://agentciv.io/problems/authentication-required",
            "title": "Authentication required",
            "status": 401,
            "code": "authentication_required"
        });
        write_response(
            &mut stream,
            "401 Unauthorized",
            "APPLICATION/PROBLEM+JSON; charset=utf-8",
            "Cache-Control: no-store\r\nWWW-Authenticate: AgentCiv-Sig realm=\"a, b\", Bearer realm=\"test\"\r\n",
            &body,
        );
    });
    let response = Client::new()
        .get(format!("http://{address}/events"))
        .send()
        .unwrap();
    check_auth_response(response).unwrap();
    worker.join().unwrap();

    // 7. race_recovery refuses invalid/empty peer credentials before any network call.
    let report = race_recovery::run(
        "http://127.0.0.1:1/.well-known/agentciv",
        ("agent:w", "w-tok"),
        ("agent:r", "r-tok"),
        Some(("agent:p", "")),
        "race-prepare",
        std::path::Path::new("unused.json"),
    );
    assert!(!report.passed());
    assert_eq!(report.cases[0].id, "race_recovery.input");
}
