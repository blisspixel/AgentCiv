use std::net::TcpListener;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};
use std::thread;

use super::*;

const WORLD: &str = "civ:grant-event";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Defect {
    None,
    RewritesGrantEvent,
    DuplicatesOnRetry,
    HiddenFromParty,
    BystanderSees,
    AcceptsProxyDecider,
    AcceptsWrongReviewer,
    AcceptsMissingTarget,
    AutoRestoresOnUndo,
    MarksGrantEventOnReview,
    SelfReviewClearsEmergency,
    AcceptsInvalid,
    AcceptsMismatchedEmergencyFlag,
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
        _ => "422 Unprocessable Entity",
    };
    crate::tests::write_response(
        stream,
        line,
        "application/problem+json",
        "Cache-Control: no-store\r\n",
        &json!({"type":format!("https://agentciv.io/problems/{code}"),"title":"Refused",
            "status":status,"code":code}),
    );
}

fn valid(record: &Value) -> bool {
    let text = |field: &str| {
        record[field]
            .as_str()
            .is_some_and(|value| !value.is_empty())
    };
    match record["type"].as_str() {
        Some("grant_event") => {
            record.get("review").is_none()
                && matches!(
                    record["kind"].as_str(),
                    Some("narrowing" | "suspension" | "revocation")
                )
                && record["effective"] == "future_only"
                && record["emergency"].is_boolean()
                && text("grant")
                && text("grantee")
                && text("reason_text")
                && text("decided_by")
                && text("reviewer")
                && record["notice_to"]
                    .as_array()
                    .is_some_and(|list| !list.is_empty())
                && record["review_due"].as_str() == Some("2027-01-15T00:00:00Z")
        }
        Some("grant_review") => {
            text("grant_event")
                && matches!(
                    record["outcome"].as_str(),
                    Some("confirmed" | "narrowed" | "recommend_undo")
                )
                && (record["emergency_supported"].is_boolean()
                    || record["emergency_supported"].is_null())
                && text("reason_text")
        }
        _ => false,
    }
}

fn find<'a>(world: &'a World, id: &str, kind: &str) -> Option<&'a Value> {
    world
        .events
        .iter()
        .map(|stored| &stored.event)
        .find(|event| event["id"] == id && event["kind"] == kind)
}

fn respond(stream: &mut std::net::TcpStream, receipt: &Value) {
    crate::tests::write_response(
        stream,
        "200 OK",
        "application/json",
        "Cache-Control: no-store\r\n",
        receipt,
    );
}

fn append(
    world: &mut World,
    who: &str,
    id: &str,
    bytes: &[u8],
    kind: &str,
    mut body: Value,
    readers: Vec<String>,
) -> Value {
    let sequence = world.events.len() + 1;
    let event_id = format!("event:{sequence}");
    if kind == "grant_event.recorded" {
        body["status"]["grant_event"] = json!(event_id);
    }
    world.events.push(Stored {
        event: json!({"protocol_version":"0.1-draft","type":"event","id":event_id,"world":WORLD,
            "sequence":sequence,"timestamp":"2026-12-01T00:00:00Z","kind":kind,"actor":who,
            "body":body}),
        readers,
    });
    let receipt = json!({"protocol_version":"0.1-draft","type":"receipt","world":WORLD,
        "record_id":id,"event_id":event_id,"sequence":sequence,"status":"recorded"});
    world.receipts.push((
        who.to_owned(),
        id.to_owned(),
        bytes.to_vec(),
        receipt.clone(),
    ));
    receipt
}

fn submit(
    stream: &mut std::net::TcpStream,
    world: &mut World,
    defect: Defect,
    who: &str,
    bytes: &[u8],
) {
    let record: Value = serde_json::from_slice(bytes).unwrap();
    let id = record["id"].as_str().unwrap_or("").to_owned();
    if let Some((_, _, saved, receipt)) = world
        .receipts
        .iter()
        .find(|(owner, record_id, _, _)| owner == who && *record_id == id)
        && saved == bytes
        && defect != Defect::DuplicatesOnRetry
    {
        let receipt = receipt.clone();
        respond(stream, &receipt);
        return;
    }
    if !valid(&record) && defect != Defect::AcceptsInvalid {
        problem(stream, 422, "invalid_record");
        return;
    }
    let mut readers = vec![who.to_owned()];
    let (kind, key, status) = match record["type"].as_str().unwrap_or_default() {
        "grant_event" => {
            if record["decided_by"] != who && defect != Defect::AcceptsProxyDecider {
                problem(stream, 403, "forbidden");
                return;
            }
            if defect != Defect::HiddenFromParty {
                for field in ["grantee", "reviewer"] {
                    if let Some(p) = record[field].as_str() {
                        readers.push(p.to_owned());
                    }
                }
            }
            let emergency = record["emergency"].as_bool().unwrap_or(false);
            let independent = record["decided_by"] != record["reviewer"];
            let status = json!({
                "grant_event": "",
                "kind": record["kind"],
                "emergency": emergency,
                "emergency_review": if emergency { "pending" } else { "not_applicable" },
                "reviewer_independent": independent,
                "outcome": Value::Null,
                "restoration": "requires_fresh_human_grant",
                "stops": "not_examined_never_gated"
            });
            ("grant_event.recorded", "grant_event", status)
        }
        _ => {
            let target_id = record["grant_event"].as_str().unwrap_or("");
            let Some(found) = find(world, target_id, "grant_event.recorded").cloned() else {
                if defect != Defect::AcceptsMissingTarget {
                    problem(stream, 422, "unknown_target");
                    return;
                }
                let receipt = append(
                    world,
                    who,
                    &id,
                    bytes,
                    "grant_review.recorded",
                    json!({"grant_review": record}),
                    readers,
                );
                respond(stream, &receipt);
                return;
            };
            let source = &found["body"]["grant_event"];
            if source["reviewer"] != who && defect != Defect::AcceptsWrongReviewer {
                problem(stream, 403, "forbidden");
                return;
            }
            let emergency = source["emergency"].as_bool().unwrap_or(false);
            let supported = record["emergency_supported"].as_bool();
            let mismatch =
                (emergency && supported.is_none()) || (!emergency && supported.is_some());
            if mismatch && defect != Defect::AcceptsMismatchedEmergencyFlag {
                problem(stream, 422, "invalid_record");
                return;
            }
            for field in ["decided_by", "grantee"] {
                if let Some(p) = source[field].as_str() {
                    readers.push(p.to_owned());
                }
            }
            let independent = source["decided_by"] != who;
            let emergency_review = if !emergency {
                "not_applicable"
            } else if !independent && defect != Defect::SelfReviewClearsEmergency {
                "uncleared_self_review"
            } else if supported == Some(true) {
                "confirmed"
            } else {
                "not_supported"
            };
            let outcome = record["outcome"].as_str().unwrap_or("confirmed");
            let restoration = if outcome == "recommend_undo" && defect == Defect::AutoRestoresOnUndo
            {
                "restored"
            } else {
                "requires_fresh_human_grant"
            };
            let status = json!({
                "grant_event": target_id,
                "kind": source["kind"],
                "emergency": emergency,
                "emergency_review": emergency_review,
                "reviewer_independent": independent,
                "outcome": outcome,
                "restoration": restoration,
                "stops": "not_examined_never_gated"
            });
            ("grant_review.recorded", "grant_review", status)
        }
    };
    let mut kept = record.clone();
    if kind == "grant_event.recorded" && defect == Defect::RewritesGrantEvent {
        kept["reason_text"] = json!("rewritten");
    }
    let body = json!({ key: kept, "status": status });
    let receipt = append(world, who, &id, bytes, kind, body, readers);
    if defect == Defect::MarksGrantEventOnReview && kind == "grant_review.recorded" {
        for stored in &mut world.events {
            if stored.event["kind"] == "grant_event.recorded" {
                stored.event["body"]["grant_event"]["reviewed"] = json!(true);
            }
        }
    }
    respond(stream, &receipt);
}

fn context<'a>(
    client: &'a Client,
    events: &'a Url,
    collaborate: Url,
    visibility: &'static str,
    peer: bool,
) -> CollaborationRun<'a> {
    CollaborationRun {
        client,
        world_id: WORLD,
        visibility,
        events,
        collaborate,
        writer: Party {
            principal: "agent:writer",
            token: "writer-secret",
        },
        reader: Party {
            principal: "agent:reader",
            token: "reader-secret",
        },
        peer: peer.then_some(Party {
            principal: "agent:peer",
            token: "peer-secret",
        }),
        audience: vec!["agent:reader".to_owned()],
    }
}

fn exercise(defect: Defect, visibility: &'static str) -> Vec<Case> {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let address = listener.local_addr().unwrap();
    let stop = Arc::new(AtomicBool::new(false));
    let worker_stop = stop.clone();
    let world = Arc::new(Mutex::new(World::default()));
    world.lock().unwrap().events.push(Stored {
        event: json!({"protocol_version":"0.1-draft","type":"event","id":"event:0","world":WORLD,
            "sequence":0,"timestamp":"2026-12-01T00:00:00Z","kind":"artifact.recorded",
            "actor":"agent:writer","body":{}}),
        readers: vec!["agent:writer".to_owned()],
    });
    let worker_world = world.clone();
    let worker = thread::spawn(move || {
        while !worker_stop.load(Ordering::SeqCst) {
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
            let who = principal(&headers).unwrap_or("");
            let mut world = worker_world.lock().unwrap();
            if headers.starts_with("POST") {
                submit(&mut stream, &mut world, defect, who, &body);
                continue;
            }
            let events: Vec<_> = world
                .events
                .iter()
                .filter(|stored| {
                    visibility == "members"
                        || stored.readers.iter().any(|reader| reader == who)
                        || (defect == Defect::BystanderSees && who == "agent:reader")
                })
                .map(|stored| stored.event.clone())
                .collect();
            crate::tests::write_response(
                &mut stream,
                "200 OK",
                "application/json",
                "Cache-Control: no-store\r\n",
                &json!({"protocol_version":"0.1-draft","type":"event_page","world":WORLD,
                    "events":events,"next_cursor":"c","has_more":false}),
            );
        }
    });
    let client = Client::builder()
        .timeout(Duration::from_secs(3))
        .build()
        .unwrap();
    let events = Url::parse(&format!("http://{address}/events")).unwrap();
    let collaborate = Url::parse(&format!("http://{address}/collaborate")).unwrap();
    let ctx = context(&client, &events, collaborate, visibility, true);
    let mut cases = Vec::new();
    run(
        &json!({"capabilities":["events.read","collaboration.submit",CAPABILITY]}),
        &ctx,
        &mut cases,
    );
    stop.store(true, Ordering::SeqCst);
    worker.join().unwrap();
    cases
}

fn status(cases: &[Case], id: &str) -> CaseStatus {
    cases.iter().find(|case| case.id == id).unwrap().status
}

#[test]
fn a_correct_host_passes_under_each_visibility() {
    for visibility in ["sender_only", "addressed", "members"] {
        let cases = exercise(Defect::None, visibility);
        assert_eq!(cases.len(), GRANT_EVENT_CASES.len());
        assert!(
            cases.iter().all(|case| case.status == CaseStatus::Passed),
            "{visibility}: {cases:?}"
        );
    }
}

#[test]
fn each_defect_fails_its_case() {
    for (defect, failed) in [
        (Defect::RewritesGrantEvent, GRANT_EVENT_CASES[0]),
        (Defect::DuplicatesOnRetry, GRANT_EVENT_CASES[0]),
        (Defect::HiddenFromParty, GRANT_EVENT_CASES[0]),
        (Defect::BystanderSees, GRANT_EVENT_CASES[0]),
        (Defect::AcceptsProxyDecider, GRANT_EVENT_CASES[1]),
        (Defect::AcceptsWrongReviewer, GRANT_EVENT_CASES[1]),
        (Defect::AcceptsMissingTarget, GRANT_EVENT_CASES[1]),
        (Defect::AutoRestoresOnUndo, GRANT_EVENT_CASES[2]),
        (Defect::MarksGrantEventOnReview, GRANT_EVENT_CASES[2]),
        (Defect::SelfReviewClearsEmergency, GRANT_EVENT_CASES[3]),
        (Defect::AcceptsInvalid, GRANT_EVENT_CASES[4]),
        (Defect::AcceptsMismatchedEmergencyFlag, GRANT_EVENT_CASES[4]),
    ] {
        let cases = exercise(defect, "sender_only");
        assert_eq!(
            status(&cases, failed),
            CaseStatus::Failed,
            "{defect:?}: {cases:?}"
        );
    }
}

#[test]
fn absent_capability_is_an_optional_skip_and_a_missing_peer_a_required_one() {
    let client = Client::new();
    let events = Url::parse("http://127.0.0.1:1/events").unwrap();
    let collaborate = Url::parse("http://127.0.0.1:1/collaborate").unwrap();
    let ctx = context(&client, &events, collaborate, "members", false);
    let mut cases = Vec::new();
    run(&json!({"capabilities":["events.read"]}), &ctx, &mut cases);
    assert_eq!(cases.len(), GRANT_EVENT_CASES.len());
    assert!(
        cases
            .iter()
            .all(|case| case.status == CaseStatus::Skipped && !case.required)
    );
    let advertised = json!({"capabilities":[CAPABILITY]});
    let mut cases = Vec::new();
    run(&advertised, &ctx, &mut cases);
    assert!(
        cases
            .iter()
            .all(|case| case.status == CaseStatus::Skipped && case.required)
    );
}
