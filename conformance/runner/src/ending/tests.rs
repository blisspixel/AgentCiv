use std::net::TcpListener;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::thread;

use super::*;

const WORLD: &str = "civ:ending";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Defect {
    None,
    VariesByCredential,
    HiddenFromReader,
    WithActor,
    SkipsVersion,
    StaleEvent,
}

fn notice(version: u64, end: Option<&str>, previous: Option<&str>, basis: Option<&str>) -> Value {
    json!({"protocol_version":"0.1-draft","type":"event","id":format!("event:{version}"),
        "world":WORLD,"sequence":version,"timestamp":format!("2026-12-0{version}T00:00:00Z"),
        "kind":"ending.noticed","actor":null,"body":{"ending":{"planned_end":end,
        "previous_planned_end":previous,"short_notice_basis":basis,"version":version}}})
}

fn exercise(defect: Defect, pointer: Value, history: Vec<Value>) -> Vec<Case> {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let address = listener.local_addr().unwrap();
    let stop = Arc::new(AtomicBool::new(false));
    let worker_stop = stop.clone();
    let worker_pointer = pointer.clone();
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
            let (headers, _) = crate::tests::read_raw(&mut stream);
            let target = headers.split_whitespace().nth(1).unwrap_or("").to_owned();
            let reader = headers.contains("Bearer reader-secret");
            let body = if target == "/.well-known/agentciv" {
                let mut pointer = worker_pointer.clone();
                if defect == Defect::VariesByCredential && headers.contains("Bearer ") {
                    pointer["version"] = json!(9);
                }
                json!({"ending": pointer})
            } else {
                let mut events = history.clone();
                if defect == Defect::HiddenFromReader && reader {
                    events.clear();
                }
                json!({"protocol_version":"0.1-draft","type":"event_page","world":WORLD,
                    "events":events,"next_cursor":"c","has_more":false})
            };
            crate::tests::write_response(
                &mut stream,
                "200 OK",
                "application/json",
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
        visibility: "sender_only",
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
    let world = json!({"capabilities":["events.read",CAPABILITY],"ending":pointer});
    let mut cases = Vec::new();
    run(&world, &discovery, &ctx, &mut cases);
    stop.store(true, Ordering::SeqCst);
    worker.join().unwrap();
    cases
}

fn standard(defect: Defect) -> Vec<Case> {
    let pointer = json!({"planned_end":"2026-12-12T00:00:00Z","noticed_at":"2026-12-02T00:00:00Z",
        "short_notice_basis":"Funding ends early.","version":2});
    let mut first = notice(1, Some("2027-02-01T00:00:00Z"), None, None);
    let mut second = notice(
        2,
        Some("2026-12-12T00:00:00Z"),
        Some("2027-02-01T00:00:00Z"),
        Some("Funding ends early."),
    );
    match defect {
        Defect::WithActor => second["actor"] = json!("agent:operator"),
        Defect::SkipsVersion => first["body"]["ending"]["version"] = json!(0),
        Defect::StaleEvent => second["body"]["ending"]["short_notice_basis"] = Value::Null,
        _ => {}
    }
    exercise(defect, pointer, vec![first, second])
}

fn status(cases: &[Case], id: &str) -> CaseStatus {
    cases.iter().find(|case| case.id == id).unwrap().status
}

#[test]
fn a_consistent_notice_passes_while_planned_and_after_removal() {
    let cases = standard(Defect::None);
    assert!(
        cases.iter().all(|case| case.status == CaseStatus::Passed),
        "{cases:?}"
    );
    let removed = json!({"planned_end":null,"noticed_at":"2026-12-02T00:00:00Z",
        "short_notice_basis":null,"version":2});
    let history = vec![
        notice(1, Some("2027-02-01T00:00:00Z"), None, None),
        notice(2, None, Some("2027-02-01T00:00:00Z"), None),
    ];
    let cases = exercise(Defect::None, removed, history);
    assert!(
        cases.iter().all(|case| case.status == CaseStatus::Passed),
        "{cases:?}"
    );
}

#[test]
fn each_defect_fails_its_case() {
    for (defect, failed) in [
        (Defect::VariesByCredential, ENDING_CASES[0]),
        (Defect::HiddenFromReader, ENDING_CASES[1]),
        (Defect::WithActor, ENDING_CASES[1]),
        (Defect::SkipsVersion, ENDING_CASES[1]),
        (Defect::StaleEvent, ENDING_CASES[1]),
    ] {
        let cases = standard(defect);
        assert_eq!(
            status(&cases, failed),
            CaseStatus::Failed,
            "{defect:?}: {cases:?}"
        );
    }
}

#[test]
fn descriptor_shape_enforces_the_notice_period_unless_a_basis_is_stated() {
    let base = json!({"planned_end":"2027-01-01T00:00:00Z","noticed_at":"2026-12-02T00:00:00Z",
        "short_notice_basis":null,"version":1});
    assert!(check_shape(&base).is_ok());
    for (field, value) in [
        ("planned_end", json!("2026-12-31T23:59:59Z")),
        ("planned_end", json!("2026-12-01T00:00:00Z")),
        ("planned_end", json!("2027-01-01")),
        ("planned_end", json!(7)),
        ("noticed_at", json!("yesterday")),
        ("version", json!(0)),
        ("short_notice_basis", json!("")),
        ("short_notice_basis", json!("x".repeat(501))),
    ] {
        let mut changed = base.clone();
        changed[field] = value;
        assert!(check_shape(&changed).is_err(), "{field}");
    }
    let mut short = base.clone();
    short["planned_end"] = json!("2026-12-10T00:00:00Z");
    short["short_notice_basis"] = json!("\u{e9}".repeat(500));
    assert!(check_shape(&short).is_ok());
    let mut removed = base.clone();
    removed["planned_end"] = Value::Null;
    assert!(check_shape(&removed).is_ok());
    removed["short_notice_basis"] = json!("left over");
    assert!(check_shape(&removed).is_err());
}

#[test]
fn utc_seconds_reads_only_the_exact_form() {
    assert_eq!(utc_seconds("1970-01-01T00:00:00Z"), Some(0));
    assert_eq!(utc_seconds("2000-03-01T00:00:00Z"), Some(951_868_800));
    assert_eq!(utc_seconds("2024-02-29T23:59:59Z"), Some(1_709_251_199));
    for bad in [
        "2023-02-29T00:00:00Z",
        "2026-13-01T00:00:00Z",
        "2026-04-31T00:00:00Z",
        "2026-12-01T24:00:00Z",
        "2026-12-01T00:00:00+00:00",
        "2026-12-01 00:00:00Z",
        "2026-12-01T00:00:0aZ",
    ] {
        assert_eq!(utc_seconds(bad), None, "{bad}");
    }
}

#[test]
fn absent_capability_is_an_optional_skip() {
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
    assert_eq!(cases.len(), ENDING_CASES.len());
    assert!(
        cases
            .iter()
            .all(|case| case.status == CaseStatus::Skipped && !case.required)
    );
    // A malformed pointer fails the descriptor case; an unreachable host fails both.
    let mut cases = Vec::new();
    run(
        &json!({"capabilities":[CAPABILITY],"ending":{"version":1}}),
        &discovery,
        &ctx,
        &mut cases,
    );
    assert!(cases.iter().all(|case| case.status == CaseStatus::Failed));
}
