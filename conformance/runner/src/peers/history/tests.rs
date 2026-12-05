use std::net::TcpListener;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::thread;

use super::*;

const VECTORS: &str = include_str!("../../../../vectors/room-key-rotation-vectors.json");
const WORLD: &str = "civ:example-commons.01";
const STATEMENT_2: &str = "6654b6282318479e08a00e7f096127311faa7f2fa1a99eb6301481a2b7f36a96";

fn vectors() -> Value {
    serde_json::from_str(VECTORS).unwrap()
}

fn key_id(name: &str) -> String {
    vectors()["keys"][name]["key_id"]
        .as_str()
        .unwrap()
        .to_owned()
}

fn room_key(name: &str) -> Value {
    let key = &vectors()["keys"][name];
    json!({"alg": key["alg"], "key_id": key["key_id"], "public_key_b64": key["pubkey_b64"]})
}

fn chain_document() -> String {
    vectors()["cases"]
        .as_array()
        .unwrap()
        .iter()
        .find(|case| case["id"] == "valid-ed25519-chain")
        .and_then(|case| case["document_json"].as_str())
        .unwrap()
        .to_owned()
}

/// A faithful record of e2 -> e3 citing statement 2 of the vector chain.
fn record() -> Value {
    json!({"key_ids": [key_id("key_e3")], "previous_key_ids": [key_id("key_e2")], "version": 2,
        "rotation": {"first_sequence": 2, "last_sequence": 2, "content_sha256": STATEMENT_2}})
}

fn event(sequence: u64, record: &Value, actor: Option<&str>) -> Value {
    json!({"protocol_version":"0.1-draft","type":"event","id":format!("event:{sequence}"),"world":WORLD,
        "sequence":sequence,"timestamp":"2026-12-03T00:00:00Z","kind":"room_key.changed","actor":actor,
        "body":{"room_keys":record}})
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Defect {
    None,
    HidesFromReader,
    StaleLatest,
    WithActor,
    WrongDigest,
    WrongFirst,
    Uncited,
}

/// Serve `/events` and the rotation document, run the case, and return it.
fn exercise(defect: Defect, rotations: bool) -> Case {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let address = listener.local_addr().unwrap();
    let stop = Arc::new(AtomicBool::new(false));
    let worker_stop = stop.clone();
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
            if target == "/.well-known/agentciv-room-keys.json" {
                let body = chain_document();
                let head = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                std::io::Write::write_all(&mut stream, head.as_bytes()).unwrap();
                std::io::Write::write_all(&mut stream, body.as_bytes()).unwrap();
                continue;
            }
            let reader = headers.contains("Bearer reader-secret");
            let first = json!({"key_ids": [key_id("key_e2")], "previous_key_ids": null,
                "version": 1, "rotation": null});
            let mut latest = record();
            match defect {
                Defect::WrongDigest => latest["rotation"]["content_sha256"] = json!("0".repeat(64)),
                Defect::WrongFirst => latest["rotation"]["first_sequence"] = json!(1),
                Defect::Uncited => latest["rotation"] = Value::Null,
                _ => {}
            }
            let mut events = Vec::new();
            if !(reader && defect == Defect::HidesFromReader) {
                events.push(event(1, &first, None));
                if defect != Defect::StaleLatest {
                    let actor = (defect == Defect::WithActor).then_some("agent:writer");
                    events.push(event(2, &latest, actor));
                }
            }
            crate::tests::write_response(
                &mut stream,
                "200 OK",
                "application/json",
                "Cache-Control: no-store\r\n",
                &json!({"protocol_version":"0.1-draft","type":"event_page","world":WORLD,"events":events,"next_cursor":"c","has_more":false}),
            );
        }
    });
    let client = Client::builder()
        .timeout(Duration::from_secs(3))
        .build()
        .unwrap();
    let events = Url::parse(&format!("http://{address}/events")).unwrap();
    let discovery = Url::parse(&format!("http://{address}/.well-known/agentciv")).unwrap();
    let ctx = context(&client, &events);
    let mut capabilities = vec!["events.read", "messages.submit", CAPABILITY];
    let mut endpoints = json!({});
    if rotations {
        capabilities.push(ROTATIONS_CAPABILITY);
        endpoints["room_key_rotations"] = json!(format!(
            "http://{address}/.well-known/agentciv-room-keys.json"
        ));
    }
    let world = json!({"capabilities": capabilities, "endpoints": endpoints,
        "room_keys": [room_key("key_e3")]});
    let mut cases = Vec::new();
    run(&world, &discovery, &ctx, &mut cases);
    stop.store(true, Ordering::SeqCst);
    worker.join().unwrap();
    assert_eq!(cases.len(), 1);
    cases.remove(0)
}

fn context<'a>(client: &'a Client, events: &'a Url) -> CollaborationRun<'a> {
    CollaborationRun {
        client,
        world_id: WORLD,
        visibility: "sender_only",
        events,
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
    }
}

#[test]
fn a_faithful_record_passes_and_its_cited_statements_are_checked() {
    let case = exercise(Defect::None, true);
    assert_eq!(case.status, CaseStatus::Passed, "{case:?}");
    assert_eq!(
        case.evidence,
        Some(json!({"rotation_cited": true, "statements_checked": [2], "version": 2}))
    );
    // Without a served document the citation cannot be compared; the record still passes.
    let case = exercise(Defect::None, false);
    assert_eq!(case.status, CaseStatus::Passed, "{case:?}");
    assert_eq!(
        case.evidence,
        Some(json!({"rotation_cited": true, "version": 2}))
    );
    let case = exercise(Defect::Uncited, true);
    assert_eq!(case.status, CaseStatus::Passed, "{case:?}");
    assert_eq!(
        case.evidence,
        Some(json!({"rotation_cited": false, "version": 2}))
    );
}

#[test]
fn each_defect_fails_the_case() {
    for defect in [
        Defect::HidesFromReader,
        Defect::StaleLatest,
        Defect::WithActor,
        Defect::WrongDigest,
        Defect::WrongFirst,
    ] {
        let case = exercise(defect, true);
        assert_eq!(case.status, CaseStatus::Failed, "{defect:?}: {case:?}");
    }
}

#[test]
fn the_event_shape_is_held_to_the_descriptor() {
    let expected = [key_id("key_e3")];
    let good = event(2, &record(), None);
    assert_eq!(check_event(&good, Some(&expected)), Ok(()));
    assert!(check_event(&good, None).is_err());
    for (field, value) in [
        ("key_ids", json!("e3")),
        ("key_ids", json!([1])),
        ("version", json!(0)),
        ("previous_key_ids", json!([key_id("key_e3")])),
    ] {
        let mut bad = record();
        bad[field] = value;
        assert!(
            check_event(&event(2, &bad, None), Some(&expected)).is_err(),
            "{field}"
        );
    }
    for (field, value) in [
        ("first_sequence", json!(3)),
        ("last_sequence", json!(0)),
        ("content_sha256", json!("A".repeat(64))),
    ] {
        let mut bad = record();
        bad["rotation"][field] = value;
        assert!(
            check_event(&event(2, &bad, None), Some(&expected)).is_err(),
            "{field}"
        );
    }
    // A removal names no keys, and a removal cannot cite a rotation.
    let removed = json!({"key_ids": null, "previous_key_ids": [key_id("key_e3")], "version": 3,
        "rotation": null});
    assert_eq!(check_event(&event(3, &removed, None), None), Ok(()));
    let mut cited = removed;
    cited["rotation"] = record()["rotation"].clone();
    assert!(check_event(&event(3, &cited, None), None).is_err());
    // A malformed document or a last statement with other keys is refused.
    assert!(check_cited(&record(), "{}").is_err());
    let mut other = record();
    other["key_ids"] = json!([key_id("key_e2")]);
    assert!(check_cited(&other, &chain_document()).is_err());
}

#[test]
fn absent_capability_skips_and_a_descriptor_without_room_keys_expects_null() {
    let client = Client::new();
    let events = Url::parse("http://127.0.0.1:1/events").unwrap();
    let discovery = Url::parse("http://127.0.0.1:1/.well-known/agentciv").unwrap();
    let ctx = context(&client, &events);
    let mut cases = Vec::new();
    run(
        &json!({"capabilities":["events.read"]}),
        &discovery,
        &ctx,
        &mut cases,
    );
    assert_eq!(cases.len(), 1);
    assert!(cases[0].status == CaseStatus::Skipped && !cases[0].required);
    assert_eq!(expected_key_ids(&json!({})), Ok(None));
    assert!(expected_key_ids(&json!({"room_keys": []})).is_err());
    assert_eq!(
        expected_key_ids(&json!({"room_keys": [room_key("key_e3")]})),
        Ok(Some(vec![key_id("key_e3")]))
    );
    // An unreachable events endpoint fails the case rather than skipping it.
    let mut cases = Vec::new();
    run(
        &json!({"capabilities":[CAPABILITY]}),
        &discovery,
        &ctx,
        &mut cases,
    );
    assert_eq!(cases[0].status, CaseStatus::Failed);
}
