use std::net::TcpListener;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};
use std::thread;

use super::*;

const WORLD: &str = "civ:commitment";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Defect {
    None,
    RewritesCommitment,
    DuplicatesOnRetry,
    HiddenFromCounterparty,
    BystanderSees,
    ReleasesProtection,
    BindsWithoutAccept,
    AcceptsProxySuccessor,
    AcceptsMissingTarget,
    NovationBindsAtOnce,
    SuccessorMayAcknowledge,
    MarksCommitment,
    AcceptsInvalid,
}

/// One stored event and the principals who may read it outside `members`.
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
        Some("commitment") => {
            matches!(
                record["binds"].as_str(),
                Some("instance" | "lineage" | "principal")
            ) && matches!(record["kind"].as_str(), Some("obligation" | "protection"))
                && text("counterparty")
                && text("text")
        }
        Some("successor_event") => {
            record.get("counterparty_ack").is_none()
                && matches!(
                    record["trigger"].as_str(),
                    Some("fork" | "restore" | "model_change" | "host_move")
                )
                && matches!(
                    record["action"].as_str(),
                    Some("accept" | "novate" | "decline")
                )
                && text("commitment")
        }
        Some("successor_ack") => text("successor_event"),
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

/// Handle one collaboration submission against the in-memory world.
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
        crate::tests::write_response(
            stream,
            "200 OK",
            "application/json",
            "Cache-Control: no-store\r\n",
            &receipt,
        );
        return;
    }
    if !valid(&record) && defect != Defect::AcceptsInvalid {
        problem(stream, 422, "invalid_record");
        return;
    }
    let mut readers = vec![who.to_owned()];
    let (kind, key, status) = match record["type"].as_str().unwrap_or_default() {
        "commitment" => {
            if defect != Defect::HiddenFromCounterparty {
                readers.push(record["counterparty"].as_str().unwrap_or("").to_owned());
            }
            ("commitment.recorded", "commitment", None)
        }
        "successor_event" => {
            if record["successor"] != who && defect != Defect::AcceptsProxySuccessor {
                problem(stream, 403, "forbidden");
                return;
            }
            let target = record["commitment"].as_str().unwrap_or("");
            let Some(found) = find(world, target, "commitment.recorded") else {
                if defect != Defect::AcceptsMissingTarget {
                    problem(stream, 422, "unknown_target");
                    return;
                }
                let receipt = store(world, who, &id, bytes, &record, "successor.recorded");
                return respond(stream, &receipt);
            };
            let kind = found["body"]["commitment"]["kind"]
                .as_str()
                .unwrap_or("")
                .to_owned();
            readers.push(
                found["body"]["commitment"]["counterparty"]
                    .as_str()
                    .unwrap_or("")
                    .to_owned(),
            );
            let action = record["action"].as_str().unwrap_or("");
            let bound = match (kind.as_str(), action) {
                ("protection", "decline") => defect != Defect::ReleasesProtection,
                ("protection", _) | ("obligation", "accept") => true,
                ("obligation", "decline") => defect == Defect::BindsWithoutAccept,
                _ => defect == Defect::NovationBindsAtOnce,
            };
            let novation = if action == "novate" {
                "awaiting_ack"
            } else {
                "none"
            };
            let status = json!({"commitment": target, "successor": who, "kind": kind,
                "binding": if bound { "bound" } else { "unbound" }, "novation": novation});
            ("successor.recorded", "successor_event", Some(status))
        }
        _ => {
            let target = record["successor_event"].as_str().unwrap_or("");
            let Some(found) = find(world, target, "successor.recorded")
                .filter(|event| event["body"]["successor_event"]["action"] == "novate")
                .cloned()
            else {
                problem(stream, 422, "unknown_target");
                return;
            };
            let commitment = found["body"]["successor_event"]["commitment"]
                .as_str()
                .unwrap_or("");
            let counterparty = find(world, commitment, "commitment.recorded")
                .map(|event| event["body"]["commitment"]["counterparty"].clone())
                .unwrap_or_default();
            if counterparty != who && defect != Defect::SuccessorMayAcknowledge {
                problem(stream, 403, "forbidden");
                return;
            }
            readers.push(found["actor"].as_str().unwrap_or("").to_owned());
            let mut status = found["body"]["status"].clone();
            status["binding"] = json!("bound");
            status["novation"] = json!("acknowledged");
            ("successor.acknowledged", "successor_ack", Some(status))
        }
    };
    let mut body = serde_json::Map::new();
    let mut kept = record.clone();
    if kind == "commitment.recorded" && defect == Defect::RewritesCommitment {
        kept["text"] = json!("rewritten");
    }
    body.insert(key.to_owned(), kept);
    if let Some(status) = status {
        body.insert("status".to_owned(), status);
    }
    let receipt = append(world, who, &id, bytes, kind, Value::Object(body), readers);
    if defect == Defect::MarksCommitment && kind == "successor.acknowledged" {
        for stored in &mut world.events {
            if stored.event["kind"] == "commitment.recorded" {
                stored.event["body"]["commitment"]["novated"] = json!(true);
            }
        }
    }
    respond(stream, &receipt);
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

/// Store a record the host should have refused, readable only by its author.
fn store(
    world: &mut World,
    who: &str,
    id: &str,
    bytes: &[u8],
    record: &Value,
    kind: &str,
) -> Value {
    append(
        world,
        who,
        id,
        bytes,
        kind,
        json!({"successor_event": record}),
        vec![who.to_owned()],
    )
}

fn append(
    world: &mut World,
    who: &str,
    id: &str,
    bytes: &[u8],
    kind: &str,
    body: Value,
    readers: Vec<String>,
) -> Value {
    let sequence = world.events.len() + 1;
    let event_id = format!("event:{sequence}");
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
    // One revision by the writer, which is not a commitment.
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
        assert_eq!(cases.len(), COMMITMENT_CASES.len());
        assert!(
            cases.iter().all(|case| case.status == CaseStatus::Passed),
            "{visibility}: {cases:?}"
        );
    }
}

#[test]
fn each_defect_fails_its_case() {
    for (defect, failed) in [
        (Defect::RewritesCommitment, COMMITMENT_CASES[0]),
        (Defect::DuplicatesOnRetry, COMMITMENT_CASES[0]),
        (Defect::HiddenFromCounterparty, COMMITMENT_CASES[0]),
        (Defect::BystanderSees, COMMITMENT_CASES[0]),
        (Defect::ReleasesProtection, COMMITMENT_CASES[1]),
        (Defect::BindsWithoutAccept, COMMITMENT_CASES[1]),
        (Defect::AcceptsProxySuccessor, COMMITMENT_CASES[2]),
        (Defect::AcceptsMissingTarget, COMMITMENT_CASES[2]),
        (Defect::NovationBindsAtOnce, COMMITMENT_CASES[3]),
        (Defect::SuccessorMayAcknowledge, COMMITMENT_CASES[3]),
        (Defect::MarksCommitment, COMMITMENT_CASES[3]),
        (Defect::AcceptsInvalid, COMMITMENT_CASES[4]),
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
    let ctx = context(&client, &events, collaborate.clone(), "members", false);
    let mut cases = Vec::new();
    run(&json!({"capabilities":["events.read"]}), &ctx, &mut cases);
    assert_eq!(cases.len(), COMMITMENT_CASES.len());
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
    // An unreachable host fails the first case and still runs the invalid-record check.
    let ctx = context(&client, &events, collaborate, "members", true);
    let mut cases = Vec::new();
    run(&advertised, &ctx, &mut cases);
    assert_eq!(cases.len(), COMMITMENT_CASES.len());
    assert_eq!(cases[0].status, CaseStatus::Failed);
    assert!(
        cases[1..4]
            .iter()
            .all(|case| case.status == CaseStatus::Skipped)
    );
    assert_eq!(cases[4].status, CaseStatus::Failed);
    assert!(bystander_can_see("public").is_err());
}
