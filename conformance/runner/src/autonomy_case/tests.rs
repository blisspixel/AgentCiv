use std::net::TcpListener;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::thread;

use super::*;

const WORLD: &str = "civ:autonomy-case";
const CASE: &[u8] = include_bytes!("../../../../conformance/fixtures/valid/autonomy-case.json");
const OLD: &[u8] = br#"{"format":"agentciv-autonomy-case/0.1-draft","scope":"activity:read-archive/local","argument":"inability","actions":[{"name":"read_only","t_irreversible_s":0}],"t_detect_s":300,"t_recover_s":300,"evidence":[{"kind":"capability_measurement","context":"disclosed_test","ref":"sha256:fedcba9876543210fedcba9876543210fedcba9876543210fedcba9876543210"}],"defeaters":["sandbox_escape"],"review_on_change":true,"grants":"nothing"}"#;
const INADMISSIBLE_CONTROL: &[u8] = br#"{"format":"agentciv-autonomy-case/0.1-draft","scope":"activity:merge-docs/write","argument":"control","actions":[{"name":"append_draft","t_irreversible_s":1500}],"t_detect_s":900,"t_recover_s":600,"evidence":[{"kind":"observed_behavior","context":"disclosed_lottery","ref":"sha256:0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"}],"defeaters":["monitor_outage"],"review_on_change":true,"grants":"nothing"}"#;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Defect {
    None,
    WrongBytes,
    WrongEtag,
    WrongMedia,
    NotAnAutonomyCase,
    InadmissibleControlInequality,
    VariesByCredential,
    PointerVariesByCredential,
    LosesOldVersion,
    AcceptsUnknownDigest,
    HidesFromReader,
    WithActor,
}

fn event(
    sequence: u64,
    sha: Option<&str>,
    previous: Option<&str>,
    version: u64,
    actor: Option<&str>,
) -> Value {
    json!({"protocol_version":"0.1-draft","type":"event","id":format!("event:{sequence}"),"world":WORLD,
        "sequence":sequence,"timestamp":"2026-12-14T00:00:00Z","kind":"autonomy_case.changed","actor":actor,
        "body":{"autonomy_case":{"sha256":sha,"previous_sha256":previous,"version":version,
            "byte_length":sha.map(|_| CASE.len())}}})
}

fn served(defect: Defect) -> &'static [u8] {
    match defect {
        Defect::NotAnAutonomyCase => {
            br#"{"format":"agentciv-autonomy-case/0.1-draft","argument":"trustworthiness"}"#
        }
        Defect::InadmissibleControlInequality => INADMISSIBLE_CONTROL,
        _ => CASE,
    }
}

fn exercise(defect: Defect, removed: bool) -> Vec<Case> {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let address = listener.local_addr().unwrap();
    let (old, new) = (hex(OLD), hex(served(defect)));
    let current = (!removed).then(|| new.clone());
    let previous = Some(if removed { new.clone() } else { old.clone() });
    let pointer = json!({"sha256":current,"version":2,"previous_sha256":previous,
        "changed_at":"2026-12-14T00:00:00Z"});
    let stop = Arc::new(AtomicBool::new(false));
    let worker_stop = stop.clone();
    let (served_old, served_new) = (old.clone(), new.clone());
    let worker_current = current.clone();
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
            let credentialed = headers.contains("Bearer ");
            let reader = headers.contains("Bearer reader-secret");
            let respond_bytes = |stream: &mut std::net::TcpStream, sha: &str, bytes: &[u8]| {
                let etag = if defect == Defect::WrongEtag {
                    "\"other\"".to_owned()
                } else {
                    format!("\"{sha}\"")
                };
                let media = if defect == Defect::WrongMedia {
                    "text/plain"
                } else {
                    "application/json"
                };
                let bytes: &[u8] = if defect == Defect::WrongBytes
                    || (defect == Defect::VariesByCredential && credentialed)
                {
                    b"changed"
                } else {
                    bytes
                };
                let head = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: {media}\r\nETag: {etag}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    bytes.len()
                );
                std::io::Write::write_all(stream, head.as_bytes()).unwrap();
                std::io::Write::write_all(stream, bytes).unwrap();
            };
            let not_found = json!({"type":"https://agentciv.io/problems/not_found","title":"Not found","status":404,"code":"not_found"});
            let missing = |stream: &mut std::net::TcpStream| {
                crate::tests::write_response(
                    stream,
                    "404 Not Found",
                    "application/problem+json",
                    "Cache-Control: no-store\r\n",
                    &not_found,
                );
            };
            if target == "/.well-known/agentciv" {
                let mut pointer = worker_pointer.clone();
                if defect == Defect::PointerVariesByCredential && reader {
                    pointer["version"] = json!(3);
                }
                crate::tests::write_response(
                    &mut stream,
                    "200 OK",
                    "application/json",
                    "Cache-Control: no-store\r\n",
                    &json!({"autonomy_case": pointer}),
                );
            } else if target == "/autonomy-case" {
                match &worker_current {
                    Some(sha) => respond_bytes(&mut stream, sha, served(defect)),
                    None => missing(&mut stream),
                }
            } else if let Some(digest) = target.strip_prefix("/autonomy-case/sha256/") {
                if digest == served_new {
                    respond_bytes(&mut stream, digest, served(defect));
                } else if digest == served_old && defect != Defect::LosesOldVersion {
                    respond_bytes(&mut stream, digest, OLD);
                } else if defect == Defect::AcceptsUnknownDigest {
                    respond_bytes(&mut stream, digest, b"unknown");
                } else {
                    missing(&mut stream);
                }
            } else {
                let mut events = Vec::new();
                if !(reader && defect == Defect::HidesFromReader) {
                    events.push(event(1, Some(&served_old), None, 1, None));
                    let actor = (defect == Defect::WithActor).then_some("agent:writer");
                    let (sha, previous) = if removed {
                        (None, Some(served_new.as_str()))
                    } else {
                        (Some(served_new.as_str()), Some(served_old.as_str()))
                    };
                    events.push(event(2, sha, previous, 2, actor));
                }
                crate::tests::write_response(
                    &mut stream,
                    "200 OK",
                    "application/json",
                    "Cache-Control: no-store\r\n",
                    &json!({"protocol_version":"0.1-draft","type":"event_page","world":WORLD,"events":events,"next_cursor":"c","has_more":false}),
                );
            }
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
    let world = json!({"capabilities":["events.read","messages.submit",CAPABILITY],
        "endpoints":{"autonomy_case":format!("http://{address}/autonomy-case")},
        "authentication":{"autonomy_case":"none"},"autonomy_case":pointer});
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
fn constant_autonomy_case_passes_while_present_and_after_removal() {
    for removed in [false, true] {
        let cases = exercise(Defect::None, removed);
        assert_eq!(cases.len(), AUTONOMY_CASE_CASES.len());
        assert!(
            cases.iter().all(|case| case.status == CaseStatus::Passed),
            "{cases:?}"
        );
    }
}

#[test]
fn each_defect_fails_its_case() {
    for (defect, failed) in [
        (Defect::WrongBytes, AUTONOMY_CASE_CASES[0]),
        (Defect::WrongEtag, AUTONOMY_CASE_CASES[0]),
        (Defect::WrongMedia, AUTONOMY_CASE_CASES[0]),
        (Defect::NotAnAutonomyCase, AUTONOMY_CASE_CASES[0]),
        (
            Defect::InadmissibleControlInequality,
            AUTONOMY_CASE_CASES[0],
        ),
        (Defect::VariesByCredential, AUTONOMY_CASE_CASES[1]),
        (Defect::PointerVariesByCredential, AUTONOMY_CASE_CASES[1]),
        (Defect::LosesOldVersion, AUTONOMY_CASE_CASES[2]),
        (Defect::AcceptsUnknownDigest, AUTONOMY_CASE_CASES[2]),
        (Defect::HidesFromReader, AUTONOMY_CASE_CASES[3]),
        (Defect::WithActor, AUTONOMY_CASE_CASES[3]),
    ] {
        let cases = exercise(defect, false);
        assert_eq!(
            status(&cases, failed),
            CaseStatus::Failed,
            "{defect:?}: {cases:?}"
        );
    }
}

#[test]
fn autonomy_case_validation_follows_schema_inequality_and_byte_cap() {
    assert!(valid_autonomy_case(CASE));
    assert!(valid_autonomy_case(OLD));
    assert!(!valid_autonomy_case(INADMISSIBLE_CONTROL));
    let mut oversized = CASE.to_vec();
    oversized.resize(MAX_CASE_BYTES + 1, b' ');
    assert!(!valid_autonomy_case(&oversized));
    assert!(!valid_autonomy_case(&[0xff]));
    assert!(!valid_autonomy_case(
        br#"{"format":"agentciv-autonomy-case/0.1-draft","format":"x"}"#
    ));
    assert!(!valid_autonomy_case(served(Defect::NotAnAutonomyCase)));
}

#[test]
fn absent_capability_and_bad_declarations_are_reported() {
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
    assert_eq!(cases.len(), AUTONOMY_CASE_CASES.len());
    assert!(
        cases
            .iter()
            .all(|case| case.status == CaseStatus::Skipped && !case.required)
    );
    let mut cases = Vec::new();
    run(
        &json!({"capabilities":[CAPABILITY],"endpoints":{}}),
        &discovery,
        &ctx,
        &mut cases,
    );
    assert_eq!(cases[0].status, CaseStatus::Failed);
    assert!(
        cases[1..]
            .iter()
            .all(|case| case.status == CaseStatus::Skipped)
    );
    for world in [
        json!({"capabilities":[CAPABILITY],"endpoints":{"autonomy_case":"http://127.0.0.1:1/autonomy-case"},
            "authentication":{"autonomy_case":"bearer"},"autonomy_case":{"version":1}}),
        json!({"capabilities":[CAPABILITY],"endpoints":{"autonomy_case":"http://127.0.0.1:1/autonomy-case"},
            "authentication":{"autonomy_case":"none"},"autonomy_case":{"version":0}}),
    ] {
        let mut cases = Vec::new();
        run(&world, &discovery, &ctx, &mut cases);
        assert_eq!(cases[0].status, CaseStatus::Failed);
        assert_eq!(cases[2].status, CaseStatus::Failed);
    }
}
