use std::collections::HashMap;
use std::net::TcpListener;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::thread;

use super::*;

const WORLD: &str = "civ:references";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Defect {
    None,
    IgnoresTargets,
    AcceptsWrongKind,
    LeaksHidden,
    AcceptsMalformed,
    HidesSuperseded,
    MarksResolved,
    ChangesTombstone,
    DropsReferences,
}

struct World {
    visibility: &'static str,
    defect: Defect,
    events: Vec<Value>,
    records: Vec<Value>,
    retries: HashMap<(String, String), (Vec<u8>, Value)>,
}

fn principal(headers: &str) -> Option<&'static str> {
    if headers.contains("Bearer writer-secret") {
        Some("agent:writer")
    } else if headers.contains("Bearer peer-secret") {
        Some("agent:peer")
    } else {
        None
    }
}

impl World {
    fn visible(&self, index: usize, viewer: &str) -> bool {
        let actor = self.events[index]["actor"].as_str().unwrap_or("");
        if self.records[index]["mock_hidden"] == true {
            return false;
        }
        match self.visibility {
            "members" => true,
            "addressed" => {
                actor == viewer
                    || self.records[index]["to"]
                        .as_array()
                        .is_some_and(|to| to.iter().any(|item| item == viewer))
            }
            _ => actor == viewer,
        }
    }

    fn page(&self, viewer: &str) -> Value {
        let events: Vec<_> = (0..self.events.len())
            .filter(|index| self.visible(*index, viewer))
            .map(|index| self.events[index].clone())
            .collect();
        json!({"protocol_version":"0.1-draft","type":"event_page","world":WORLD,
            "events":events,"next_cursor":"cursor:references","has_more":false})
    }

    fn revision_index(&self, viewer: &str, target: &Value) -> Result<usize, &'static str> {
        let found = (0..self.events.len()).find(|index| {
            let record = &self.records[*index];
            record["type"] == "artifact_revision"
                && record["from"] == target["from"]
                && record["artifact_id"] == target["artifact_id"]
                && record["revision"] == target["revision"]
        });
        match found {
            Some(index) if self.visible(index, viewer) => Ok(index),
            Some(_) if self.defect == Defect::LeaksHidden => Err("forbidden"),
            _ => Err("unknown_target"),
        }
    }

    fn objection_index(&self, viewer: &str, event_id: &Value) -> Result<usize, &'static str> {
        let found = self
            .events
            .iter()
            .position(|event| event["id"] == *event_id);
        match found {
            Some(index)
                if self.events[index]["kind"] != "objection.recorded"
                    && self.defect != Defect::AcceptsWrongKind =>
            {
                Err("unknown_target")
            }
            Some(index) if self.visible(index, viewer) => Ok(index),
            Some(_) if self.defect == Defect::LeaksHidden => Err("forbidden"),
            _ => Err("unknown_target"),
        }
    }

    fn shape_ok(record: &Value) -> bool {
        let list = |field: &str, keys: &[&str]| {
            let Some(value) = record.get(field) else {
                return true;
            };
            let Some(items) = value.as_array() else {
                return false;
            };
            let mut seen = Vec::new();
            (1..=16).contains(&items.len())
                && items.iter().all(|item| {
                    let fresh = !seen.contains(&item);
                    seen.push(item);
                    fresh
                        && item.as_object().is_some_and(|object| {
                            object.len() == keys.len()
                                && keys.iter().all(|key| {
                                    object.get(*key).is_some_and(|value| {
                                        value.as_str().is_some_and(|text| !text.is_empty())
                                            || value.as_u64().is_some_and(|number| number > 0)
                                    })
                                })
                        })
                })
        };
        list("supersedes", &["from", "artifact_id", "revision"])
            && list("addresses_objection", &["event_id"])
    }

    fn submit(&mut self, viewer: &str, bytes: &[u8]) -> (u16, Value) {
        let mut record: Value = serde_json::from_slice(bytes).unwrap();
        let key = (viewer.to_owned(), record["id"].as_str().unwrap().to_owned());
        if let Some((saved, receipt)) = self.retries.get(&key) {
            return if saved == bytes {
                (200, receipt.clone())
            } else {
                (409, json!("id_conflict"))
            };
        }
        if self.defect != Defect::AcceptsMalformed && !Self::shape_ok(&record) {
            return (422, json!("invalid_record"));
        }
        let mut superseded = Vec::new();
        let mut addressed = Vec::new();
        if self.defect != Defect::IgnoresTargets {
            for target in record["supersedes"].as_array().cloned().unwrap_or_default() {
                match self.revision_index(viewer, &target) {
                    Ok(index) => superseded.push(index),
                    Err(code) => return (if code == "forbidden" { 403 } else { 422 }, json!(code)),
                }
            }
            for target in record["addresses_objection"]
                .as_array()
                .cloned()
                .unwrap_or_default()
            {
                match self.objection_index(viewer, &target["event_id"]) {
                    Ok(index) => addressed.push(index),
                    Err(code) => return (if code == "forbidden" { 403 } else { 422 }, json!(code)),
                }
            }
        }
        let kind = record["type"].as_str().unwrap().to_owned();
        let receipt = if kind == "withdrawal" {
            let target = json!({"from": record["target_from"], "artifact_id": record["artifact_id"], "revision": record["revision"]});
            let index = self.revision_index(viewer, &target).unwrap();
            self.events[index]["kind"] = json!("artifact.withdrawn");
            self.events[index]["body"] = json!({});
            json!({"protocol_version":"0.1-draft","type":"receipt","world":WORLD,"record_id":record["id"],
                "event_id":self.events[index]["id"],"sequence":self.events[index]["sequence"],"status":"recorded"})
        } else {
            if kind != "artifact_revision" {
                let target = json!({"from": record["target_from"], "artifact_id": record["artifact_id"], "revision": record["revision"]});
                if let Err(code) = self.revision_index(viewer, &target) {
                    return (422, json!(code));
                }
            }
            let sequence = self.events.len() + 1;
            let event_id = format!("event:{sequence}");
            let mut receipt = json!({"protocol_version":"0.1-draft","type":"receipt","world":WORLD,
                "record_id":record["id"],"event_id":event_id,"sequence":sequence,"status":"recorded"});
            let (event_kind, field) = match kind.as_str() {
                "artifact_revision" => ("artifact.recorded", "artifact_revision"),
                "objection" => ("objection.recorded", "objection"),
                _ => ("decline.recorded", "decline"),
            };
            let mut stored = record.clone();
            if kind == "artifact_revision" {
                let revision = self
                    .records
                    .iter()
                    .filter(|other| {
                        other["type"] == "artifact_revision"
                            && other["from"] == viewer
                            && other["artifact_id"] == record["artifact_id"]
                    })
                    .count()
                    + 1;
                record["revision"] = json!(revision);
                stored["revision"] = json!(revision);
                receipt["artifact_id"] = record["artifact_id"].clone();
                receipt["revision"] = json!(revision);
                if self.defect == Defect::DropsReferences {
                    stored.as_object_mut().unwrap().remove("supersedes");
                }
            }
            self.events.push(
                json!({"protocol_version":"0.1-draft","type":"event","id":event_id,
                "world":WORLD,"sequence":sequence,"timestamp":"2026-12-01T00:00:00Z",
                "kind":event_kind,"actor":viewer,"body":{field: stored}}),
            );
            self.records.push(record);
            receipt
        };
        for index in superseded {
            match self.defect {
                Defect::HidesSuperseded => self.records[index]["mock_hidden"] = json!(true),
                Defect::ChangesTombstone if self.events[index]["kind"] == "artifact.withdrawn" => {
                    self.events[index]["body"] = json!({"superseded": true});
                }
                _ => {}
            }
        }
        if self.defect == Defect::MarksResolved {
            for index in addressed {
                self.events[index]["body"]["objection"]["resolved"] = json!(true);
            }
        }
        self.retries.insert(key, (bytes.to_vec(), receipt.clone()));
        (200, receipt)
    }
}

fn exercise(visibility: &'static str, defect: Defect, peer: bool) -> Vec<Case> {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let address = listener.local_addr().unwrap();
    let stop = Arc::new(AtomicBool::new(false));
    let worker_stop = stop.clone();
    let worker = thread::spawn(move || {
        let mut world = World {
            visibility,
            defect,
            events: Vec::new(),
            records: Vec::new(),
            retries: HashMap::new(),
        };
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
            let viewer = principal(&headers).unwrap();
            let (status, body) = if headers.starts_with("GET ") {
                (200, world.page(viewer))
            } else {
                world.submit(viewer, &bytes)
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
        peer: peer.then_some(Party {
            principal: "agent:peer",
            token: "peer-secret",
        }),
        audience: vec!["agent:reader".to_owned(), "agent:peer".to_owned()],
    };
    let world = json!({"capabilities": ["events.read", "messages.submit", "collaboration.submit", CAPABILITY]});
    let mut cases = Vec::new();
    run(&world, &ctx, &mut cases);
    stop.store(true, Ordering::SeqCst);
    worker.join().unwrap();
    cases
}

fn status(cases: &[Case], id: &str) -> CaseStatus {
    cases.iter().find(|case| case.id == id).unwrap().status
}

#[test]
fn faithful_host_passes_every_visibility() {
    for visibility in ["members", "addressed", "sender_only"] {
        let cases = exercise(visibility, Defect::None, true);
        assert_eq!(cases.len(), IDS.len(), "{visibility}");
        for case in &cases {
            let hidden_under_members = visibility == "members" && case.id == IDS[6];
            if hidden_under_members {
                assert_eq!(case.status, CaseStatus::Skipped);
                assert!(!case.required);
            } else {
                assert_eq!(case.status, CaseStatus::Passed, "{visibility}: {case:?}");
                assert!(case.required);
            }
        }
    }
}

#[test]
fn each_defect_fails_its_case() {
    for (defect, visibility, failed) in [
        (Defect::IgnoresTargets, "addressed", IDS[4]),
        (Defect::IgnoresTargets, "addressed", IDS[6]),
        (Defect::AcceptsWrongKind, "members", IDS[5]),
        (Defect::LeaksHidden, "addressed", IDS[6]),
        (Defect::LeaksHidden, "sender_only", IDS[1]),
        (Defect::AcceptsMalformed, "members", IDS[7]),
        (Defect::HidesSuperseded, "members", IDS[0]),
        (Defect::MarksResolved, "members", IDS[2]),
        (Defect::ChangesTombstone, "members", IDS[3]),
        (Defect::DropsReferences, "members", IDS[0]),
    ] {
        let cases = exercise(visibility, defect, true);
        assert_eq!(
            status(&cases, failed),
            CaseStatus::Failed,
            "{defect:?} {visibility}: {cases:?}"
        );
    }
}

#[test]
fn missing_peer_and_absent_capability_are_reported() {
    let cases = exercise("addressed", Defect::None, false);
    for id in [IDS[1], IDS[2], IDS[6]] {
        let case = cases.iter().find(|case| case.id == id).unwrap();
        assert_eq!(
            (case.status, case.required, case.detail.as_str()),
            (CaseStatus::Skipped, true, MISSING_PEER),
            "{id}"
        );
    }
    let client = Client::new();
    let events = Url::parse("http://127.0.0.1:1/events").unwrap();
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
        &json!({"capabilities": ["events.read", "messages.submit", "collaboration.submit"]}),
        &ctx,
        &mut cases,
    );
    assert_eq!(cases.len(), IDS.len());
    assert!(
        cases
            .iter()
            .all(|case| case.status == CaseStatus::Skipped && !case.required)
    );
    // An unreachable host fails the first case and skips the rest without contacting more.
    let mut cases = Vec::new();
    run(&json!({"capabilities": [CAPABILITY]}), &ctx, &mut cases);
    assert_eq!(cases[0].status, CaseStatus::Failed);
    assert!(
        cases[1..]
            .iter()
            .all(|case| case.status == CaseStatus::Skipped)
    );
}
