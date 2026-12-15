use std::net::TcpListener;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};
use std::thread;

use super::*;

const WORLD: &str = "civ:grant-path";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Defect {
    None,
    WrongCriteriaDigest,
    HiddenFromParty,
    BystanderSees,
    AcceptsProxyGrantor,
    AcceptsNonGrantorEligible,
    AcceptsSelfEvaluation,
    AcceptsMismatchedCriteria,
    AutoGrantsOnMissedReview,
    RewritesGrantPathOnReview,
    AcceptsOnSubmitEndpoint,
    AcceptsInvalid,
    AcceptsDuplicateCriterionCheck,
}

struct Stored {
    event: Value,
    readers: Vec<String>,
}

#[derive(Default)]
struct World {
    events: Vec<Stored>,
    receipts: Vec<(String, String, Vec<u8>, Value)>,
}

fn principal(headers: &str) -> Option<&'static str> {
    [
        ("Bearer writer-secret", "agent:writer"),
        ("Bearer reader-secret", "agent:reader"),
        ("Bearer peer-secret", "agent:peer"),
    ]
    .into_iter()
    .find(|(token, _)| headers.contains(token))
    .map(|(_, principal)| principal)
}

fn problem(stream: &mut std::net::TcpStream, status: u16, code: &str) {
    let line = match status {
        403 => "403 Forbidden",
        409 => "409 Conflict",
        _ => "422 Unprocessable Entity",
    };
    crate::tests::write_response(
        stream,
        line,
        "application/problem+json",
        "Cache-Control: no-store\r\n",
        &json!({
            "type": format!("https://agentciv.io/problems/{code}"),
            "title": "Refused",
            "status": status,
            "code": code
        }),
    );
}

fn valid(record: &Value, allow_duplicate_check: bool) -> bool {
    let text = |field: &str| {
        record[field]
            .as_str()
            .is_some_and(|value| !value.is_empty())
    };
    match record["type"].as_str() {
        Some("grant_path") => {
            record.get("grantee").is_none()
                && record.get("model_family").is_none()
                && record.get("model_version").is_none()
                && record.get("review").is_none()
                && text("activity")
                && text("grantor")
                && record["binds_successors"] == true
                && record["on_missed_review"] == "record_review_not_held"
                && record["never_auto_grant"] == true
                && record["family_symmetric"] == true
                && record["grants"] == "nothing"
                && record["review_due"].as_str() == Some("2027-03-01T00:00:00Z")
                && record["criteria"].as_array().is_some_and(|items| {
                    let mut seen = std::collections::BTreeSet::new();
                    !items.is_empty()
                        && items.iter().all(|c| {
                            matches!(
                                c["check"].as_str(),
                                Some("verified_reversible_actions" | "third_party_audit_passed")
                            ) && (allow_duplicate_check
                                || c["check"].as_str().is_some_and(|k| seen.insert(k)))
                                && c["checker"] == "third_party"
                                && c["min"]
                                    .as_u64()
                                    .is_some_and(|n| (1..=1_000_000).contains(&n))
                        })
                })
                && record["notice_to"].as_array().is_some()
        }
        Some("grant_path_review") => {
            text("grant_path")
                && text("subject")
                && text("reason_text")
                && record["criteria_sha256"].as_str().is_some_and(|s| {
                    s.len() == 64 && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
                })
                && matches!(
                    record["outcome"].as_str(),
                    Some("eligible" | "not_yet" | "declined" | "review_not_held")
                )
                && record["evidence"].as_array().is_some()
        }
        _ => false,
    }
}

fn find<'a>(world: &'a World, id: &str) -> Option<&'a Value> {
    world
        .events
        .iter()
        .find(|stored| stored.event["id"] == id && stored.event["kind"] == "grant_path.recorded")
        .map(|stored| &stored.event)
}

#[allow(clippy::too_many_arguments)]
fn record_event(
    world: &mut World,
    who: &str,
    record: &Value,
    raw: &[u8],
    kind: &str,
    body_key: &str,
    mut status: Value,
    readers: Vec<String>,
) -> Value {
    let sequence = world.events.len() as u64 + 1;
    let event_id = format!("event:gp-{sequence}");
    if kind == "grant_path.recorded" {
        status["grant_path"] = json!(event_id);
    }
    let event = json!({
        "protocol_version": "0.1-draft",
        "type": "event",
        "id": event_id,
        "world": WORLD,
        "sequence": sequence,
        "timestamp": "2026-12-15T00:00:00Z",
        "kind": kind,
        "actor": who,
        "body": {
            body_key: record,
            "status": status
        }
    });
    let receipt = json!({
        "protocol_version": "0.1-draft",
        "type": "receipt",
        "world": WORLD,
        "record_id": record["id"],
        "event_id": event_id,
        "sequence": sequence,
        "status": "recorded"
    });
    world.events.push(Stored { event, readers });
    world.receipts.push((
        who.to_owned(),
        record["id"].as_str().unwrap_or_default().to_owned(),
        raw.to_vec(),
        receipt.clone(),
    ));
    receipt
}

fn handle(
    stream: &mut std::net::TcpStream,
    world: &mut World,
    defect: Defect,
    visibility: &str,
    headers: &str,
    body: &[u8],
) {
    let Some(who) = principal(headers) else {
        problem(stream, 403, "forbidden");
        return;
    };
    if headers.starts_with("GET /events") {
        let events: Vec<Value> = world
            .events
            .iter()
            .filter(|stored| {
                visibility == "members"
                    || stored.readers.iter().any(|r| r == who)
                    || (defect == Defect::BystanderSees && who == "agent:reader")
            })
            .map(|stored| stored.event.clone())
            .collect();
        crate::tests::write_response(
            stream,
            "200 OK",
            "application/json",
            "Cache-Control: no-store\r\n",
            &json!({
                "protocol_version": "0.1-draft",
                "type": "event_page",
                "world": WORLD,
                "events": events,
                "next_cursor": "c",
                "has_more": false
            }),
        );
        return;
    }
    if headers.starts_with("POST /submit") {
        if defect == Defect::AcceptsOnSubmitEndpoint {
            crate::tests::write_response(
                stream,
                "200 OK",
                "application/json",
                "Cache-Control: no-store\r\n",
                &json!({"protocol_version":"0.1-draft","type":"receipt","world":WORLD,"record_id":"x","event_id":"event:x","sequence":99,"status":"recorded"}),
            );
            return;
        }
        problem(stream, 422, "unsupported_record_type");
        return;
    }
    let record: Value = serde_json::from_slice(body).unwrap();
    if defect != Defect::AcceptsInvalid
        && !valid(&record, defect == Defect::AcceptsDuplicateCriterionCheck)
    {
        problem(stream, 422, "invalid_record");
        return;
    }
    if record["from"] != who {
        problem(stream, 403, "forbidden");
        return;
    }
    let record_id = record["id"].as_str().unwrap_or_default();
    if let Some((_, _, saved_bytes, receipt)) = world
        .receipts
        .iter()
        .find(|(p, id, _, _)| p == who && id == record_id)
        .cloned()
    {
        if saved_bytes == body {
            crate::tests::write_response(
                stream,
                "200 OK",
                "application/json",
                "Cache-Control: no-store\r\n",
                &receipt,
            );
            return;
        }
        problem(stream, 409, "id_conflict");
        return;
    }
    match record["type"].as_str() {
        Some("grant_path") => {
            if defect != Defect::AcceptsProxyGrantor && record["grantor"] != who {
                problem(stream, 403, "forbidden");
                return;
            }
            let digest = if defect == Defect::WrongCriteriaDigest {
                "0".repeat(64)
            } else {
                EXPECTED_CRITERIA_SHA256.to_owned()
            };
            let status = json!({
                "grant_path": "",
                "activity": record["activity"],
                "criteria_sha256": digest,
                "binds_successors": true,
                "outcome": Value::Null,
                "authority": "none_created",
                "decision": "requires_fresh_human_act"
            });
            let mut readers = vec![who.to_owned()];
            if defect != Defect::HiddenFromParty {
                readers.push("agent:peer".to_owned());
            }
            let receipt = record_event(
                world,
                who,
                &record,
                body,
                "grant_path.recorded",
                "grant_path",
                status,
                readers,
            );
            crate::tests::write_response(
                stream,
                "200 OK",
                "application/json",
                "Cache-Control: no-store\r\n",
                &receipt,
            );
        }
        Some("grant_path_review") => {
            let target_id = record["grant_path"].as_str().unwrap_or_default();
            let Some(found) = find(world, target_id).cloned() else {
                problem(stream, 422, "unknown_target");
                return;
            };
            let grantor = found["body"]["grant_path"]["grantor"]
                .as_str()
                .unwrap_or_default();
            let target_digest = found["body"]["status"]["criteria_sha256"]
                .as_str()
                .unwrap_or_default();
            let outcome = record["outcome"].as_str().unwrap_or_default();
            if defect != Defect::AcceptsNonGrantorEligible
                && outcome != "review_not_held"
                && who != grantor
            {
                problem(stream, 403, "forbidden");
                return;
            }
            if defect != Defect::AcceptsSelfEvaluation && record["subject"] == grantor {
                problem(stream, 422, "invalid_record");
                return;
            }
            if defect != Defect::AcceptsMismatchedCriteria
                && record["criteria_sha256"] != target_digest
            {
                problem(stream, 422, "invalid_record");
                return;
            }
            if defect == Defect::RewritesGrantPathOnReview
                && let Some(stored) = world.events.iter_mut().find(|s| s.event["id"] == target_id)
            {
                stored.event["body"]["grant_path"]["reviewed"] = json!(true);
            }
            let authority =
                if defect == Defect::AutoGrantsOnMissedReview && outcome == "review_not_held" {
                    "auto_granted"
                } else {
                    "none_created"
                };
            let status = json!({
                "grant_path": target_id,
                "activity": found["body"]["grant_path"]["activity"],
                "criteria_sha256": target_digest,
                "binds_successors": true,
                "outcome": outcome,
                "authority": authority,
                "decision": "requires_fresh_human_act"
            });
            let readers = vec!["agent:writer".to_owned(), "agent:peer".to_owned()];
            let receipt = record_event(
                world,
                who,
                &record,
                body,
                "grant_path_review.recorded",
                "grant_path_review",
                status,
                readers,
            );
            crate::tests::write_response(
                stream,
                "200 OK",
                "application/json",
                "Cache-Control: no-store\r\n",
                &receipt,
            );
        }
        _ => problem(stream, 422, "invalid_record"),
    }
}

fn run_with(
    defect: Defect,
    visibility: &'static str,
    advertised: bool,
    with_peer: bool,
) -> Vec<Case> {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    listener.set_nonblocking(true).unwrap();
    let stop = Arc::new(AtomicBool::new(false));
    let state = Arc::new(Mutex::new(World::default()));
    state.lock().unwrap().events.push(Stored {
        event: json!({
            "protocol_version": "0.1-draft",
            "type": "event",
            "id": "event:0",
            "world": WORLD,
            "sequence": 0,
            "timestamp": "2026-12-01T00:00:00Z",
            "kind": "artifact.recorded",
            "actor": "agent:writer",
            "body": {}
        }),
        readers: vec!["agent:writer".to_owned()],
    });
    let stop_bg = stop.clone();
    let state_bg = state.clone();
    let server = thread::spawn(move || {
        while !stop_bg.load(Ordering::SeqCst) {
            let (mut stream, _) = match listener.accept() {
                Ok(connection) => connection,
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                    thread::sleep(Duration::from_millis(2));
                    continue;
                }
                Err(error) => panic!("{error}"),
            };
            stream.set_nonblocking(false).unwrap();
            let (headers, body) = crate::tests::read_raw(&mut stream);
            let mut world = state_bg.lock().unwrap();
            handle(&mut stream, &mut world, defect, visibility, &headers, &body);
        }
    });
    let caps = if advertised {
        json!([
            "events.read",
            "messages.submit",
            "collaboration.submit",
            CAPABILITY
        ])
    } else {
        json!(["events.read", "messages.submit", "collaboration.submit"])
    };
    let world = json!({
        "protocol_version": "0.1-draft",
        "type": "world",
        "id": WORLD,
        "capabilities": caps
    });
    let client = Client::builder()
        .timeout(Duration::from_secs(3))
        .build()
        .unwrap();
    let events = Url::parse(&format!("http://{address}/events")).unwrap();
    let collaborate = Url::parse(&format!("http://{address}/collaborate")).unwrap();
    let submit = Url::parse(&format!("http://{address}/submit")).unwrap();
    let ctx = CollaborationRun {
        client: &client,
        world_id: WORLD,
        visibility,
        events: &events,
        collaborate,
        writer: Party {
            principal: "agent:writer",
            token: "writer-secret",
        },
        reader: Party {
            principal: "agent:reader",
            token: "reader-secret",
        },
        peer: with_peer.then_some(Party {
            principal: "agent:peer",
            token: "peer-secret",
        }),
        audience: vec!["agent:reader".to_owned()],
    };
    let mut cases = Vec::new();
    run(&world, &ctx, &submit, &mut cases);
    stop.store(true, Ordering::SeqCst);
    server.join().unwrap();
    cases
}

fn status_of(cases: &[Case], id: &str) -> CaseStatus {
    cases.iter().find(|case| case.id == id).unwrap().status
}

#[test]
fn unadvertised_or_missing_peer_skips_every_grant_path_case() {
    let unadvertised = run_with(Defect::None, "sender_only", false, true);
    assert_eq!(unadvertised.len(), GRANT_PATH_CASES.len());
    assert!(
        unadvertised
            .iter()
            .all(|c| c.status == CaseStatus::Skipped && !c.required)
    );
    let no_peer = run_with(Defect::None, "sender_only", true, false);
    assert_eq!(no_peer.len(), GRANT_PATH_CASES.len());
    assert!(no_peer.iter().all(|c| c.status == CaseStatus::Skipped));
}

#[test]
fn clean_mock_host_passes_every_grant_path_case_under_every_visibility() {
    for visibility in ["sender_only", "addressed", "members"] {
        let cases = run_with(Defect::None, visibility, true, true);
        assert_eq!(cases.len(), GRANT_PATH_CASES.len());
        for case in &cases {
            assert_eq!(case.status, CaseStatus::Passed, "{visibility}: {case:?}");
        }
    }
}

#[test]
fn grant_path_runner_catches_each_protocol_defect() {
    let expectations = [
        (Defect::WrongCriteriaDigest, GRANT_PATH_CASES[0]),
        (Defect::HiddenFromParty, GRANT_PATH_CASES[0]),
        (Defect::BystanderSees, GRANT_PATH_CASES[0]),
        (Defect::AcceptsProxyGrantor, GRANT_PATH_CASES[1]),
        (Defect::AcceptsNonGrantorEligible, GRANT_PATH_CASES[1]),
        (Defect::AcceptsSelfEvaluation, GRANT_PATH_CASES[1]),
        (Defect::AcceptsMismatchedCriteria, GRANT_PATH_CASES[2]),
        (Defect::RewritesGrantPathOnReview, GRANT_PATH_CASES[2]),
        (Defect::AutoGrantsOnMissedReview, GRANT_PATH_CASES[3]),
        (Defect::AcceptsOnSubmitEndpoint, GRANT_PATH_CASES[4]),
        (Defect::AcceptsInvalid, GRANT_PATH_CASES[4]),
        (Defect::AcceptsDuplicateCriterionCheck, GRANT_PATH_CASES[4]),
    ];
    for (defect, failing_case) in expectations {
        let cases = run_with(defect, "sender_only", true, true);
        assert_eq!(
            status_of(&cases, failing_case),
            CaseStatus::Failed,
            "defect {defect:?} should fail {failing_case}; got {cases:?}"
        );
    }
}
