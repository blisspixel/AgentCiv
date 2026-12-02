use std::collections::HashMap;
use std::net::TcpListener;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::thread;

use super::*;

const WORLD: &str = "civ:changes";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Defect {
    None,
    NoWithdrawalRow,
    ReplaysContent,
    DuplicateOnRetry,
    AcceptsEventCursor,
    LeaksHidden,
    ChangesTimestamp,
    UnsortedRecorded,
}

struct World {
    visibility: &'static str,
    defect: Defect,
    events: Vec<Value>,
    audiences: Vec<Vec<String>>,
    originals: Vec<Value>,
    changes: Vec<(usize, &'static str)>,
    retries: HashMap<(String, String), (Vec<u8>, Value)>,
}

fn principal(headers: &str) -> Option<&'static str> {
    [
        ("Bearer writer-secret", "agent:writer"),
        ("Bearer reader-secret", "agent:reader"),
        ("Bearer peer-secret", "agent:peer"),
    ]
    .into_iter()
    .find(|(token, _)| headers.contains(token))
    .map(|(_, name)| name)
}

fn query_after(headers: &str) -> Option<String> {
    let target = headers.split_whitespace().nth(1)?;
    let query = target.split_once('?')?.1;
    query
        .split('&')
        .find_map(|pair| pair.strip_prefix("after="))
        .map(|value| value.replace("%3A", ":"))
}

impl World {
    fn visible(&self, index: usize, viewer: &str) -> bool {
        let actor = self.events[index]["actor"].as_str().unwrap_or("");
        match self.visibility {
            "members" => true,
            "addressed" => actor == viewer || self.audiences[index].iter().any(|to| to == viewer),
            _ => actor == viewer,
        }
    }

    fn events_page(&self, viewer: &str, after: Option<&str>) -> (u16, Value) {
        let start = match after {
            None => 0,
            Some(token) => match token
                .strip_prefix(&format!("e:{viewer}:"))
                .and_then(|n| n.parse::<usize>().ok())
            {
                Some(start) => start,
                None => return (400, json!("invalid_cursor")),
            },
        };
        let mut last = start;
        let mut page = Vec::new();
        let mut has_more = false;
        for index in start..self.events.len() {
            if page.len() == 100 {
                has_more = true;
                break;
            }
            if self.visible(index, viewer) {
                page.push(self.events[index].clone());
            }
            last = index + 1;
        }
        (
            200,
            json!({"protocol_version":"0.1-draft","type":"event_page","world":WORLD,
            "events":page,"next_cursor":format!("e:{viewer}:{last}"),"has_more":has_more}),
        )
    }

    fn changes_page(&self, viewer: &str, after: Option<&str>) -> (u16, Value) {
        let start = match after {
            None => 0,
            Some(token) => {
                let parsed = token
                    .strip_prefix("c:")
                    .or(if self.defect == Defect::AcceptsEventCursor {
                        token.strip_prefix("e:")
                    } else {
                        None
                    })
                    .and_then(|rest| rest.rsplit_once(':'))
                    .and_then(|(owner, n)| n.parse::<usize>().ok().map(|n| (owner.to_owned(), n)));
                match parsed {
                    Some((owner, _)) if owner != viewer => return (403, json!("forbidden")),
                    Some((_, n)) => n,
                    None => return (400, json!("invalid_cursor")),
                }
            }
        };
        let mut entries = Vec::new();
        let mut last = start;
        for (position, (index, change)) in self.changes.iter().enumerate().skip(start) {
            if entries.len() == 100 {
                return (
                    200,
                    json!({"protocol_version":"0.1-draft","type":"change_page","world":WORLD,
                    "changes":entries,"next_cursor":format!("c:{viewer}:{last}"),"has_more":true}),
                );
            }
            if !self.visible(*index, viewer) && self.defect != Defect::LeaksHidden {
                continue;
            }
            last = position + 1;
            let mut event = if self.defect == Defect::ReplaysContent && *change == "recorded" {
                self.originals[*index].clone()
            } else {
                self.events[*index].clone()
            };
            if self.defect == Defect::ChangesTimestamp && *change == "withdrawn" {
                event["timestamp"] = json!("2026-12-02T00:00:00Z");
            }
            entries
                .push(json!({"change":change,"changed_at":"2026-12-01T00:00:00Z","event":event}));
        }
        if self.defect == Defect::UnsortedRecorded && entries.len() > 2 {
            entries.swap(0, 1);
        }
        (
            200,
            json!({"protocol_version":"0.1-draft","type":"change_page","world":WORLD,
            "changes":entries,"next_cursor":format!("c:{viewer}:{last}"),"has_more":false}),
        )
    }

    fn submit(&mut self, viewer: &str, bytes: &[u8]) -> (u16, Value) {
        let record: Value = serde_json::from_slice(bytes).unwrap();
        let key = (viewer.to_owned(), record["id"].as_str().unwrap().to_owned());
        if let Some((saved, receipt)) = self.retries.get(&key) {
            if self.defect == Defect::DuplicateOnRetry && record["type"] == "withdrawal" {
                let index = self
                    .changes
                    .iter()
                    .rev()
                    .find(|(_, c)| *c == "withdrawn")
                    .unwrap()
                    .0;
                self.changes.push((index, "withdrawn"));
            }
            return if saved == bytes {
                (200, receipt.clone())
            } else {
                (409, json!("id_conflict"))
            };
        }
        let receipt = if record["type"] == "withdrawal" {
            let index = self
                .events
                .iter()
                .position(|event| {
                    let stored = &event["body"]["artifact_revision"];
                    stored["artifact_id"] == record["artifact_id"]
                        && stored["revision"] == record["revision"]
                        && event["actor"] == viewer
                })
                .unwrap();
            self.events[index]["kind"] = json!("artifact.withdrawn");
            self.events[index]["body"] = json!({});
            if self.defect != Defect::NoWithdrawalRow {
                self.changes.push((index, "withdrawn"));
            }
            json!({"protocol_version":"0.1-draft","type":"receipt","world":WORLD,"record_id":record["id"],
                "event_id":self.events[index]["id"],"sequence":self.events[index]["sequence"],"status":"recorded"})
        } else {
            let revision = self
                .events
                .iter()
                .filter(|event| {
                    event["actor"] == viewer
                        && event["body"]["artifact_revision"]["artifact_id"]
                            == record["artifact_id"]
                })
                .count()
                + 1;
            let mut stored = record.clone();
            stored["revision"] = json!(revision);
            let sequence = self.events.len() + 1;
            let event = json!({"protocol_version":"0.1-draft","type":"event","id":format!("event:{sequence}"),
                "world":WORLD,"sequence":sequence,"timestamp":"2026-12-01T00:00:00Z","kind":"artifact.recorded",
                "actor":viewer,"body":{"artifact_revision":stored}});
            self.audiences.push(
                record["to"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|item| item.as_str().unwrap().to_owned())
                    .collect(),
            );
            self.originals.push(event.clone());
            self.events.push(event);
            self.changes.push((sequence - 1, "recorded"));
            json!({"protocol_version":"0.1-draft","type":"receipt","world":WORLD,"record_id":record["id"],
                "event_id":format!("event:{sequence}"),"sequence":sequence,"status":"recorded",
                "artifact_id":record["artifact_id"],"revision":revision})
        };
        self.retries.insert(key, (bytes.to_vec(), receipt.clone()));
        (200, receipt)
    }
}

fn exercise(visibility: &'static str, defect: Defect, seed: usize) -> Vec<Case> {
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
            audiences: Vec::new(),
            originals: Vec::new(),
            changes: Vec::new(),
            retries: HashMap::new(),
        };
        for index in 0..seed {
            let record = json!({"protocol_version":"0.1-draft","type":"artifact_revision","id":format!("seed:{index}"),
                "artifact_id":format!("artifact:seed-{index}"),"world":WORLD,"from":"agent:writer",
                "to":["agent:reader","agent:peer"],"media_type":"application/json","body":{}});
            world.submit("agent:writer", record.to_string().as_bytes());
        }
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
            let after = query_after(&headers);
            let (status, body) = match principal(&headers) {
                None => (401, json!("authentication_required")),
                Some(viewer) if headers.starts_with("GET /changes") => {
                    world.changes_page(viewer, after.as_deref())
                }
                Some(viewer) if headers.starts_with("GET /events") => {
                    world.events_page(viewer, after.as_deref())
                }
                Some(viewer) => world.submit(viewer, &bytes),
            };
            let (line, media, body, extra) = if status == 200 {
                (
                    "200 OK".to_owned(),
                    "application/json",
                    body,
                    "Cache-Control: no-store\r\n",
                )
            } else {
                let code = body.as_str().unwrap().to_owned();
                (
                    format!("{status} Rejected"),
                    "application/problem+json",
                    json!({"type":format!("https://agentciv.io/problems/{code}"),"title":"Rejected","status":status,"code":code}),
                    if status == 401 {
                        "Cache-Control: no-store\r\nWWW-Authenticate: Bearer\r\n"
                    } else {
                        "Cache-Control: no-store\r\n"
                    },
                )
            };
            crate::tests::write_response(&mut stream, &line, media, extra, &body);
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
        audience: vec!["agent:reader".to_owned(), "agent:peer".to_owned()],
    };
    let world = json!({"capabilities": ["events.read", "messages.submit", "collaboration.submit", CAPABILITY],
        "endpoints": {"changes": format!("http://{address}/changes")}});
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
fn faithful_host_passes_every_visibility_and_paginates() {
    for (visibility, seed) in [("members", 0), ("addressed", 120), ("sender_only", 3)] {
        let cases = exercise(visibility, Defect::None, seed);
        assert_eq!(cases.len(), IDS.len());
        for case in &cases {
            if visibility == "members" && case.id == IDS[5] {
                assert_eq!((case.status, case.required), (CaseStatus::Skipped, false));
            } else {
                assert_eq!(case.status, CaseStatus::Passed, "{visibility}: {case:?}");
            }
        }
    }
}

#[test]
fn each_defect_fails_its_case() {
    for (defect, visibility, failed) in [
        (Defect::NoWithdrawalRow, "members", IDS[0]),
        (Defect::ChangesTimestamp, "members", IDS[0]),
        (Defect::ReplaysContent, "members", IDS[1]),
        (Defect::UnsortedRecorded, "members", IDS[1]),
        (Defect::DuplicateOnRetry, "members", IDS[2]),
        (Defect::AcceptsEventCursor, "members", IDS[4]),
        (Defect::LeaksHidden, "addressed", IDS[5]),
    ] {
        let cases = exercise(visibility, defect, 2);
        assert_eq!(
            status(&cases, failed),
            CaseStatus::Failed,
            "{defect:?}: {cases:?}"
        );
    }
}

#[test]
fn absent_capability_and_missing_endpoint_are_reported() {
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
        &json!({"capabilities": ["events.read"]}),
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
    let mut cases = Vec::new();
    run(
        &json!({"capabilities": [CAPABILITY], "endpoints": {}}),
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
}
