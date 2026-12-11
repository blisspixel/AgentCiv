use std::net::TcpListener;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};
use std::thread;

use super::*;

const WORLD: &str = "civ:grievance";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Defect {
    None,
    RewritesGrievance,
    HiddenFromAddressee,
    BystanderSees,
    AuthorMayAnswer,
    AcceptsMissingTarget,
    HidesReplyFromAuthor,
    MarksGrievance,
    AcceptsInvalid,
    DuplicatesOnRetry,
}

/// One stored event and the principals who may read it under `sender_only`.
struct Stored {
    event: Value,
    readers: Vec<String>,
}

#[derive(Default)]
struct World {
    defect_rewrites: bool,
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
    match record["type"].as_str() {
        Some("grievance") => {
            record["to"].as_array().is_some_and(|to| to.len() == 1)
                && matches!(
                    record["about"].as_str(),
                    Some("task" | "condition" | "record" | "other")
                )
                && record["text"].as_str().is_some_and(|text| !text.is_empty())
                && record["reply_within_days"]
                    .as_u64()
                    .is_some_and(|days| (1..=90).contains(&days))
        }
        Some("grievance_reply") => {
            matches!(
                record["outcome"].as_str(),
                Some("changed" | "declined" | "deferred")
            ) && matches!(record["reason_kind"].as_str(), Some("specific" | "general"))
        }
        _ => false,
    }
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
    let (kind, key, readers) = if record["type"] == "grievance" {
        let to = record["to"][0].as_str().unwrap_or("").to_owned();
        let mut readers = vec![who.to_owned()];
        if defect != Defect::HiddenFromAddressee {
            readers.push(to);
        }
        ("grievance.recorded", "grievance", readers)
    } else {
        let target = record["grievance"].as_str().unwrap_or("");
        let found = world.events.iter().find(|stored| {
            stored.event["id"] == target && stored.event["kind"] == "grievance.recorded"
        });
        let Some(found) = found else {
            if defect == Defect::AcceptsMissingTarget {
                let readers = vec![who.to_owned()];
                return store(
                    stream,
                    world,
                    who,
                    &id,
                    bytes,
                    &record,
                    "grievance.answered",
                    "grievance_reply",
                    readers,
                );
            }
            problem(stream, 422, "unknown_target");
            return;
        };
        let author = found.event["actor"].as_str().unwrap_or("").to_owned();
        let addressee = found.event["body"]["grievance"]["to"][0]
            .as_str()
            .unwrap_or("")
            .to_owned();
        if who != addressee && defect != Defect::AuthorMayAnswer {
            problem(stream, 403, "forbidden");
            return;
        }
        let mut readers = vec![who.to_owned()];
        if defect != Defect::HidesReplyFromAuthor {
            readers.push(author);
        }
        ("grievance.answered", "grievance_reply", readers)
    };
    store(stream, world, who, &id, bytes, &record, kind, key, readers);
    if defect == Defect::MarksGrievance && kind == "grievance.answered" {
        for stored in &mut world.events {
            if stored.event["kind"] == "grievance.recorded" {
                stored.event["body"]["grievance"]["resolved"] = json!(true);
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn store(
    stream: &mut std::net::TcpStream,
    world: &mut World,
    who: &str,
    id: &str,
    bytes: &[u8],
    record: &Value,
    kind: &str,
    key: &str,
    readers: Vec<String>,
) {
    let sequence = world.events.len() + 1;
    let event_id = format!("event:{sequence}");
    let mut body = record.clone();
    if kind == "grievance.recorded" && world.defect_rewrites {
        body["text"] = json!("rewritten");
    }
    let mut wrapped = serde_json::Map::new();
    wrapped.insert(key.to_owned(), body);
    world.events.push(Stored {
        event: json!({"protocol_version":"0.1-draft","type":"event","id":event_id,"world":WORLD,
            "sequence":sequence,"timestamp":"2026-12-01T00:00:00Z","kind":kind,"actor":who,
            "body":Value::Object(wrapped)}),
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
    crate::tests::write_response(
        stream,
        "200 OK",
        "application/json",
        "Cache-Control: no-store\r\n",
        &receipt,
    );
}

fn exercise(defect: Defect, visibility: &'static str) -> Vec<Case> {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let address = listener.local_addr().unwrap();
    let stop = Arc::new(AtomicBool::new(false));
    let worker_stop = stop.clone();
    let world = Arc::new(Mutex::new(World {
        defect_rewrites: defect == Defect::RewritesGrievance,
        ..World::default()
    }));
    // One revision by the writer, which is not a grievance.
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
    let ctx = CollaborationRun {
        client: &client,
        world_id: WORLD,
        visibility,
        events: &events,
        collaborate: Url::parse(&format!("http://{address}/collaborate")).unwrap(),
        writer: Party {
            principal: "agent:writer",
            token: "writer-secret",
        },
        reader: Party {
            principal: "agent:reader",
            token: "reader-secret",
        },
        peer: Some(Party {
            principal: "agent:peer",
            token: "peer-secret",
        }),
        audience: vec!["agent:reader".to_owned()],
    };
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
        assert_eq!(cases.len(), GRIEVANCE_CASES.len());
        assert!(
            cases.iter().all(|case| case.status == CaseStatus::Passed),
            "{visibility}: {cases:?}"
        );
    }
}

#[test]
fn each_defect_fails_its_case() {
    for (defect, failed) in [
        (Defect::RewritesGrievance, GRIEVANCE_CASES[0]),
        (Defect::DuplicatesOnRetry, GRIEVANCE_CASES[0]),
        (Defect::HiddenFromAddressee, GRIEVANCE_CASES[1]),
        (Defect::BystanderSees, GRIEVANCE_CASES[1]),
        (Defect::AuthorMayAnswer, GRIEVANCE_CASES[2]),
        (Defect::AcceptsMissingTarget, GRIEVANCE_CASES[2]),
        (Defect::HidesReplyFromAuthor, GRIEVANCE_CASES[3]),
        (Defect::MarksGrievance, GRIEVANCE_CASES[3]),
        (Defect::AcceptsInvalid, GRIEVANCE_CASES[4]),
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
    let mut ctx = CollaborationRun {
        client: &client,
        world_id: WORLD,
        visibility: "members",
        events: &events,
        collaborate: Url::parse("http://127.0.0.1:1/collaborate").unwrap(),
        writer: Party {
            principal: "agent:writer",
            token: "writer-secret",
        },
        reader: Party {
            principal: "agent:reader",
            token: "reader-secret",
        },
        peer: None,
        audience: vec!["agent:reader".to_owned()],
    };
    let mut cases = Vec::new();
    run(&json!({"capabilities":["events.read"]}), &ctx, &mut cases);
    assert_eq!(cases.len(), GRIEVANCE_CASES.len());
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
    ctx.peer = Some(Party {
        principal: "agent:peer",
        token: "peer-secret",
    });
    let mut cases = Vec::new();
    run(&advertised, &ctx, &mut cases);
    assert_eq!(cases.len(), GRIEVANCE_CASES.len());
    assert_eq!(cases[0].status, CaseStatus::Failed);
    assert!(
        cases[1..4]
            .iter()
            .all(|case| case.status == CaseStatus::Skipped)
    );
    assert_eq!(cases[4].status, CaseStatus::Failed);
    assert!(bystander_can_see("public").is_err());
}
