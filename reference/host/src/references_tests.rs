//! `collaboration.references` against the shared scenario and schema fixtures.
use crate::tests::{body_json, client, config, problem_code};
use crate::{Credential, Visibility, start_test_host};
use reqwest::header::{AUTHORIZATION, CONTENT_TYPE};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use tempfile::tempdir;

const PRINCIPALS: [(&str, &str); 2] = [
    ("agent:author", "token-author"),
    ("agent:peer", "token-peer"),
];

fn fixtures(directory: &str, prefix: &str) -> Vec<PathBuf> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../conformance/fixtures");
    let mut paths: Vec<_> = std::fs::read_dir(root.join(directory))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with(prefix) && name.ends_with(".json"))
        })
        .collect();
    paths.sort();
    assert!(!paths.is_empty(), "no fixtures in {directory}");
    paths
}

fn token(principal: &str) -> &'static str {
    PRINCIPALS
        .iter()
        .find(|(name, _)| *name == principal)
        .map(|(_, token)| *token)
        .unwrap()
}

fn visibility(name: &str) -> Visibility {
    match name {
        "members" => Visibility::Members,
        "addressed" => Visibility::Addressed,
        "sender_only" => Visibility::SenderOnly,
        other => panic!("unknown visibility {other}"),
    }
}

fn post(base: &str, token: &str, raw: &[u8]) -> reqwest::blocking::Response {
    client()
        .post(format!("{base}/collaborate"))
        .header(AUTHORIZATION, format!("Bearer {token}"))
        .header(CONTENT_TYPE, "application/json")
        .body(raw.to_vec())
        .send()
        .unwrap()
}

fn history(base: &str, token: &str) -> Vec<Value> {
    body_json(
        client()
            .get(format!("{base}/events"))
            .header(AUTHORIZATION, format!("Bearer {token}"))
            .send()
            .unwrap(),
    )["events"]
        .as_array()
        .unwrap()
        .clone()
}

/// Replace `"$N.event_id"` strings with the event id from step N's receipt.
fn substitute(value: &mut Value, receipts: &[Value]) {
    match value {
        Value::String(text) => {
            if let Some(index) = text
                .strip_prefix('$')
                .and_then(|rest| rest.strip_suffix(".event_id"))
            {
                *value = receipts[index.parse::<usize>().unwrap()]["event_id"].clone();
            }
        }
        Value::Array(items) => items.iter_mut().for_each(|item| substitute(item, receipts)),
        Value::Object(map) => map.values_mut().for_each(|item| substitute(item, receipts)),
        _ => {}
    }
}

async fn start(world: &str, policy: Visibility) -> (crate::TestHost, String, tempfile::TempDir) {
    let directory = tempdir().unwrap();
    let mut settings = config(directory.path(), policy);
    settings.world_id = world.to_owned();
    settings.max_payload_bytes = 8192;
    settings.credentials = PRINCIPALS
        .iter()
        .map(|(principal, token)| Credential {
            principal: (*principal).to_owned(),
            token: Some((*token).to_owned()),
            read: true,
            write: true,
        })
        .collect();
    let host = start_test_host(settings).await.unwrap();
    let base = host
        .discovery
        .trim_end_matches("/.well-known/agentciv")
        .to_owned();
    (host, base, directory)
}

fn run_scenario(base: &str, fixture: &Value, label: &str) {
    let mut receipts: Vec<Value> = Vec::new();
    for (index, step) in fixture["steps"].as_array().unwrap().iter().enumerate() {
        let principal = step["as"].as_str().unwrap();
        let mut record = step["record"].clone();
        substitute(&mut record, &receipts);
        let bytes = record.to_string().into_bytes();
        let before: Vec<_> = PRINCIPALS
            .iter()
            .map(|(_, token)| history(base, token))
            .collect();
        let response = post(base, token(principal), &bytes);
        let expected = step["expect"]["status"].as_u64().unwrap();
        if expected != 200 {
            assert_eq!(
                problem_code(response),
                (
                    u16::try_from(expected).unwrap(),
                    step["expect"]["code"].as_str().unwrap().to_owned()
                ),
                "{label} step {index}"
            );
            for (position, (_, token)) in PRINCIPALS.iter().enumerate() {
                assert_eq!(
                    history(base, token),
                    before[position],
                    "{label} step {index}: rejection changed history"
                );
            }
            receipts.push(Value::Null);
            continue;
        }
        assert_eq!(response.status(), 200, "{label} step {index}");
        let receipt = body_json(response);
        if record["type"] == "artifact_revision" {
            let retry = body_json(post(base, token(principal), &bytes));
            assert_eq!(retry, receipt, "{label} step {index}: retry receipt");
            let after = history(base, token(principal));
            let event = after
                .iter()
                .find(|event| event["id"] == receipt["event_id"])
                .unwrap();
            let mut stored = record.clone();
            stored["revision"] = receipt["revision"].clone();
            assert_eq!(event["body"]["artifact_revision"], stored, "{label}");
            assert_eq!(event["kind"], "artifact.recorded");
            let position = PRINCIPALS
                .iter()
                .position(|(name, _)| *name == principal)
                .unwrap();
            assert_eq!(
                &after[..after.len() - 1],
                &before[position][..],
                "{label} step {index}: a referenced target changed"
            );
            for target in before[position].iter() {
                assert!(target.get("resolved").is_none());
                assert!(target["body"].get("resolved").is_none());
            }
        }
        receipts.push(receipt);
    }
}

#[tokio::test]
async fn shared_reference_scenarios_hold_under_each_visibility() {
    let mut exercised = 0;
    for path in fixtures("collaboration-references", "") {
        let fixture: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(fixture["capability"], "collaboration.references");
        let label = path.file_name().unwrap().to_string_lossy().into_owned();
        for policy in fixture["visibility"].as_array().unwrap() {
            let (host, base, _directory) = start(
                fixture["world"].as_str().unwrap(),
                visibility(policy.as_str().unwrap()),
            )
            .await;
            let descriptor_base = base.clone();
            let fixture = fixture.clone();
            let label = format!("{label} under {policy}");
            tokio::task::spawn_blocking(move || {
                let descriptor = body_json(
                    client()
                        .get(format!("{descriptor_base}/.well-known/agentciv"))
                        .send()
                        .unwrap(),
                );
                assert!(
                    descriptor["capabilities"]
                        .as_array()
                        .unwrap()
                        .contains(&json!("collaboration.references"))
                );
                run_scenario(&base, &fixture, &label);
            })
            .await
            .unwrap();
            drop(host);
            exercised += 1;
        }
    }
    assert!(exercised >= 30, "{exercised}");
}

#[tokio::test]
async fn malformed_reference_fixtures_are_invalid_records_and_not_stored() {
    let (_host, base, _directory) = start("civ:references", Visibility::Members).await;
    tokio::task::spawn_blocking(move || {
        let seed = json!({"protocol_version":"0.1-draft","type":"artifact_revision",
            "id":"submission:seed","artifact_id":"artifact:archive-plan","world":"civ:references",
            "from":"agent:author","to":["agent:peer"],"media_type":"application/json",
            "body":{"text":"seed"}});
        assert_eq!(
            post(&base, "token-author", seed.to_string().as_bytes()).status(),
            200
        );
        let before = history(&base, "token-author");
        let paths = fixtures("invalid/collaboration-artifact", "references-");
        for path in &paths {
            let mut record: Value = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
            record["world"] = json!("civ:references");
            record["from"] = json!("agent:author");
            assert_eq!(
                problem_code(post(&base, "token-author", record.to_string().as_bytes())),
                (422, "invalid_record".into()),
                "{}",
                path.display()
            );
        }
        // Exact integer comparison: two spellings of one revision are a duplicate.
        let mut base_record = seed.clone();
        base_record["id"] = json!("submission:spellings");
        base_record["supersedes"] = json!([
            {"from":"agent:author","artifact_id":"artifact:archive-plan","revision":"ONE"},
            {"from":"agent:author","artifact_id":"artifact:archive-plan","revision":"TWO"}
        ]);
        for (first, second) in [("1", "1.0"), ("1", "1e0"), ("10e-1", "1")] {
            let raw = base_record
                .to_string()
                .replace("\"ONE\"", first)
                .replace("\"TWO\"", second);
            assert_eq!(
                problem_code(post(&base, "token-author", raw.as_bytes())),
                (422, "invalid_record".into()),
                "{first} {second}"
            );
        }
        for spelling in ["1.00000000000000000001", "1e-999", "9007199254740992"] {
            let mut single = seed.clone();
            single["id"] = json!("submission:inexact");
            single["supersedes"] =
                json!([{"from":"agent:author","artifact_id":"artifact:archive-plan","revision":"ONE"}]);
            let raw = single.to_string().replace("\"ONE\"", spelling);
            assert_eq!(
                problem_code(post(&base, "token-author", raw.as_bytes())),
                (422, "invalid_record".into()),
                "{spelling}"
            );
        }
        // An exact integral spelling resolves to the same visible target.
        let mut integral = seed.clone();
        integral["id"] = json!("submission:integral");
        integral["supersedes"] =
            json!([{"from":"agent:author","artifact_id":"artifact:archive-plan","revision":"ONE"}]);
        let raw = integral.to_string().replace("\"ONE\"", "1.0");
        assert_eq!(post(&base, "token-author", raw.as_bytes()).status(), 200);
        let after = history(&base, "token-author");
        assert_eq!(after.len(), before.len() + 1);
        assert_eq!(&after[..before.len()], &before[..]);
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn reference_targets_follow_read_grant_and_redaction() {
    let directory = tempdir().unwrap();
    let mut settings = config(directory.path(), Visibility::Members);
    settings.max_payload_bytes = 8192;
    settings.credentials.push(Credential {
        principal: "agent:writer-only".into(),
        token: Some("token-writer-only".to_owned()),
        read: false,
        write: true,
    });
    let host = start_test_host(settings).await.unwrap();
    let base = host
        .discovery
        .trim_end_matches("/.well-known/agentciv")
        .to_owned();
    let store = crate::store::Store::open(
        &directory.path().join("world.sqlite"),
        "civ:local",
        Visibility::Members,
        60,
        &[
            ("agent:abc123".to_owned(), true, true),
            ("agent:reader".to_owned(), true, false),
            ("agent:writer-only".to_owned(), false, true),
        ],
    )
    .unwrap();
    tokio::task::spawn_blocking(move || {
        let revision = json!({"protocol_version":"0.1-draft","type":"artifact_revision",
            "id":"submission:source","artifact_id":"artifact:source","world":"civ:local",
            "from":"agent:abc123","to":["agent:reader"],"media_type":"application/json",
            "body":{"text":"source"}});
        let source = body_json(post(&base, "token-writer", revision.to_string().as_bytes()));
        let objection = json!({"protocol_version":"0.1-draft","type":"objection",
            "id":"submission:concern","world":"civ:local","from":"agent:abc123",
            "to":["agent:reader"],"artifact_id":"artifact:source","target_from":"agent:abc123",
            "revision":1,"body":{"text":"concern"}});
        let concern = body_json(post(
            &base,
            "token-writer",
            objection.to_string().as_bytes(),
        ));
        // Without a read grant, a principal sees only its own records, even under members.
        let mut foreign = revision.clone();
        foreign["id"] = json!("submission:foreign");
        foreign["from"] = json!("agent:writer-only");
        foreign["artifact_id"] = json!("artifact:foreign");
        foreign["supersedes"] =
            json!([{"from":"agent:abc123","artifact_id":"artifact:source","revision":1}]);
        assert_eq!(
            problem_code(post(
                &base,
                "token-writer-only",
                foreign.to_string().as_bytes()
            )),
            (422, "unknown_target".into())
        );
        foreign.as_object_mut().unwrap().remove("supersedes");
        foreign["addresses_objection"] = json!([{"event_id": concern["event_id"]}]);
        assert_eq!(
            problem_code(post(
                &base,
                "token-writer-only",
                foreign.to_string().as_bytes()
            )),
            (422, "unknown_target".into())
        );
        // An operator-redacted objection is no longer an objection target.
        let sequence = concern["sequence"].as_i64().unwrap();
        assert!(store.redact_event(sequence).unwrap());
        let mut answer = revision.clone();
        answer["id"] = json!("submission:answer");
        answer["addresses_objection"] = json!([{"event_id": concern["event_id"]}]);
        assert_eq!(
            problem_code(post(&base, "token-writer", answer.to_string().as_bytes())),
            (422, "unknown_target".into())
        );
        answer["addresses_objection"] = json!([{"event_id": source["event_id"]}]);
        assert_eq!(
            problem_code(post(&base, "token-writer", answer.to_string().as_bytes())),
            (422, "unknown_target".into())
        );
    })
    .await
    .unwrap();
}

#[test]
fn exact_supersedes_revisions_rejects_absent_and_malformed_lists() {
    use crate::validate::exact_supersedes_revisions;
    assert_eq!(exact_supersedes_revisions(b"{}"), None);
    assert_eq!(exact_supersedes_revisions(b"not json"), None);
    assert_eq!(exact_supersedes_revisions(br#"{"supersedes":{}}"#), None);
    assert_eq!(exact_supersedes_revisions(br#"{"supersedes":[{}]}"#), None);
    assert_eq!(
        exact_supersedes_revisions(br#"{"supersedes":[{"revision":0}]}"#),
        None
    );
    assert_eq!(
        exact_supersedes_revisions(br#"{"supersedes":[{"revision":2},{"revision":3e0}]}"#),
        Some(vec![2, 3])
    );
}
