use std::net::TcpListener;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::thread;

use super::*;

const WORLD: &str = "civ:basis";
const ROOT: &str = "1111111111111111111111111111111111111111111111111111111111111111";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Defect {
    None,
    DropsBasis,
    AcceptsWrongRoot,
    AcceptsFuture,
    AcceptsMalformed,
    RejectsSecond,
    BadCheckpoint,
}

fn shape_ok(basis: &Value) -> bool {
    basis.as_object().is_some_and(|object| {
        object.len() == 2
            && object["checkpoint_root_sha256"]
                .as_str()
                .is_some_and(|root| {
                    root.len() == 64
                        && root
                            .bytes()
                            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
                })
            && object
                .get("max_sequence")
                .and_then(Value::as_u64)
                .is_some_and(|size| size > 0)
    })
}

fn exercise(defect: Defect, checkpoints: bool) -> Vec<Case> {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let address = listener.local_addr().unwrap();
    let stop = Arc::new(AtomicBool::new(false));
    let worker_stop = stop.clone();
    let worker = thread::spawn(move || {
        let mut events: Vec<Value> = Vec::new();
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
            let (headers, bytes) = crate::tests::read_raw(&mut stream);
            let (status, body) = if headers.starts_with("GET /checkpoint") {
                let root = if defect == Defect::BadCheckpoint {
                    "short"
                } else {
                    ROOT
                };
                (200, json!({"tree_size": 5, "root_hash_sha256": root}))
            } else if headers.starts_with("GET ") {
                (
                    200,
                    json!({"protocol_version":"0.1-draft","type":"event_page","world":WORLD,
                    "events":events,"next_cursor":"c","has_more":false}),
                )
            } else {
                let mut record: Value = serde_json::from_slice(&bytes).unwrap();
                let basis = record["basis"].clone();
                let wrong =
                    checkpoints && basis["checkpoint_root_sha256"] != ROOT && shape_ok(&basis);
                let future =
                    checkpoints && basis["max_sequence"].as_u64().is_some_and(|size| size > 5);
                let second = record["id"].as_str().is_some_and(|id| id.contains("peer"));
                if !shape_ok(&basis) && defect != Defect::AcceptsMalformed {
                    (422, json!("invalid_record"))
                } else if (wrong && defect != Defect::AcceptsWrongRoot)
                    || (future && defect != Defect::AcceptsFuture)
                {
                    (422, json!("unknown_basis"))
                } else if second && defect == Defect::RejectsSecond {
                    (409, json!("id_conflict"))
                } else {
                    let sequence = events.len() + 1;
                    record["revision"] = json!(1);
                    if defect == Defect::DropsBasis {
                        record.as_object_mut().unwrap().remove("basis");
                    }
                    let actor = record["from"].clone();
                    events.push(json!({"protocol_version":"0.1-draft","type":"event","id":format!("event:{sequence}"),
                        "world":WORLD,"sequence":sequence,"timestamp":"2026-12-01T00:00:00Z",
                        "kind":"artifact.recorded","actor":actor,"body":{"artifact_revision":record}}));
                    (
                        200,
                        json!({"protocol_version":"0.1-draft","type":"receipt","world":WORLD,
                        "record_id":record["id"],"event_id":format!("event:{sequence}"),"sequence":sequence,
                        "status":"recorded","artifact_id":record["artifact_id"],"revision":1}),
                    )
                }
            };
            let (line, media, body) = if status == 200 {
                ("200 OK".to_owned(), "application/json", body)
            } else {
                let code = body.as_str().unwrap().to_owned();
                (
                    format!("{status} Rejected"),
                    "application/problem+json",
                    json!({"type":format!("https://agentciv.io/problems/{code}"),"title":"Rejected","status":status,"code":code}),
                )
            };
            crate::tests::write_response(
                &mut stream,
                &line,
                media,
                "Cache-Control: no-store\r\n",
                &body,
            );
        }
    });
    let client = Client::builder()
        .timeout(Duration::from_secs(3))
        .build()
        .unwrap();
    let events = Url::parse(&format!("http://{address}/events")).unwrap();
    let discovery = Url::parse(&format!("http://{address}/.well-known/agentciv")).unwrap();
    let ctx = CollaborationRun {
        client: &client,
        world_id: WORLD,
        visibility: "members",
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
    let mut world = json!({"capabilities":["events.read","messages.submit",CAPABILITY],
        "endpoints":{"checkpoint":format!("http://{address}/checkpoint")}});
    if checkpoints {
        world["checkpoints"] = json!({"format":"c2sp.org/tlog-checkpoint","path":"/checkpoint"});
    }
    let mut cases = Vec::new();
    run(&world, &discovery, &ctx, &mut cases);
    stop.store(true, Ordering::SeqCst);
    worker.join().unwrap();
    cases
}

fn status(cases: &[Case], id: &str) -> CaseStatus {
    cases.iter().find(|case| case.id == id).unwrap().status
}

#[test]
fn faithful_hosts_pass_with_and_without_checkpoints() {
    let verified = exercise(Defect::None, true);
    assert!(
        verified
            .iter()
            .all(|case| case.status == CaseStatus::Passed),
        "{verified:?}"
    );
    let claimed = exercise(Defect::None, false);
    for case in &claimed {
        if case.id == IDS[2] || case.id == IDS[3] {
            assert_eq!((case.status, case.required), (CaseStatus::Skipped, false));
        } else {
            assert_eq!(case.status, CaseStatus::Passed, "{case:?}");
        }
    }
}

#[test]
fn each_defect_fails_its_case() {
    for (defect, failed) in [
        (Defect::DropsBasis, IDS[0]),
        (Defect::RejectsSecond, IDS[1]),
        (Defect::AcceptsWrongRoot, IDS[2]),
        (Defect::AcceptsFuture, IDS[3]),
        (Defect::AcceptsMalformed, IDS[4]),
        (Defect::BadCheckpoint, IDS[0]),
    ] {
        let cases = exercise(defect, true);
        assert_eq!(
            status(&cases, failed),
            CaseStatus::Failed,
            "{defect:?}: {cases:?}"
        );
    }
}

#[test]
fn absent_capability_is_optional_and_skipped() {
    let client = Client::new();
    let events = Url::parse("http://127.0.0.1:1/events").unwrap();
    let discovery = Url::parse("http://127.0.0.1:1/.well-known/agentciv").unwrap();
    let ctx = CollaborationRun {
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
    run(
        &json!({"capabilities":["events.read"]}),
        &discovery,
        &ctx,
        &mut cases,
    );
    assert_eq!(cases.len(), IDS.len());
    assert!(
        cases
            .iter()
            .all(|case| case.status == CaseStatus::Skipped && !case.required)
    );
}
