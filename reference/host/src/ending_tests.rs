//! `world.ending`: a planned ending recorded once per change at startup, the same descriptor for
//! every reader, a visible `ending.noticed` event, and fixed refusals that record nothing.
use crate::store::unix_to_rfc3339;
use crate::tests::{body_json, client, config};
use crate::{
    Credential, HostConfig, HostError, NOTICE_PERIOD_SECONDS, PLANNED_ENDING_INVALID,
    PLANNED_ENDING_PAST, PLANNED_ENDING_SHORT_NOTICE, PlannedEnding, Visibility, checked_config,
    load_config, start_test_host,
};
use reqwest::header::AUTHORIZATION;
use serde_json::{Value, json};
use std::path::Path;
use tempfile::tempdir;

const READERS: [Option<&str>; 4] = [
    Some("token-writer"),
    Some("token-reader"),
    Some("token-peer"),
    None,
];
const DAY: i64 = 86_400;

fn days_from_now(days: i64) -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    unix_to_rfc3339(i64::try_from(now).unwrap() + days * DAY).unwrap()
}

fn ending(planned_end: &str, basis: Option<&str>) -> PlannedEnding {
    PlannedEnding {
        planned_end: planned_end.to_owned(),
        short_notice_basis: basis.map(str::to_owned),
    }
}

fn settings(directory: &Path, planned: Option<PlannedEnding>) -> HostConfig {
    let mut settings = config(directory, Visibility::SenderOnly);
    settings.credentials.push(Credential {
        principal: "agent:peer".to_owned(),
        token: Some("token-peer".to_owned()),
        read: true,
        write: true,
    });
    settings.planned_ending = planned;
    settings
}

async fn base(settings: HostConfig) -> (crate::TestHost, String) {
    let host = start_test_host(settings).await.unwrap();
    let base = host
        .discovery
        .trim_end_matches("/.well-known/agentciv")
        .to_owned();
    (host, base)
}

fn get(url: &str, token: Option<&str>) -> Value {
    let request = client().get(url);
    body_json(
        match token {
            Some(token) => request.header(AUTHORIZATION, format!("Bearer {token}")),
            None => request,
        }
        .send()
        .unwrap(),
    )
}

fn notices(base: &str, token: &str) -> Vec<Value> {
    get(&format!("{base}/events"), Some(token))["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|event| event["kind"] == "ending.noticed")
        .cloned()
        .collect()
}

fn validate(schema: &str, instance: &Value) {
    let message: Value =
        serde_json::from_str(include_str!("../../../schemas/message.schema.json")).unwrap();
    let id = message["$id"].as_str().unwrap().to_owned();
    let registry = jsonschema::Registry::new()
        .add(&id, message)
        .unwrap()
        .prepare()
        .unwrap();
    let schema: Value = serde_json::from_str(schema).unwrap();
    let validator = jsonschema::options()
        .with_registry(&registry)
        .should_validate_formats(true)
        .build(&schema)
        .unwrap();
    assert!(validator.is_valid(instance), "{instance}");
}

/// Every reader, with or without a credential, receives the same `ending` object; returns it.
fn constant_descriptor(base: &str) -> Value {
    let mut seen = Vec::new();
    for token in READERS {
        let descriptor = get(&format!("{base}/.well-known/agentciv"), token);
        assert!(
            descriptor["capabilities"]
                .as_array()
                .unwrap()
                .contains(&json!("world.ending"))
        );
        validate(
            include_str!("../../../schemas/world.schema.json"),
            &descriptor,
        );
        seen.push(descriptor["ending"].clone());
    }
    assert!(seen.windows(2).all(|pair| pair[0] == pair[1]), "{seen:?}");
    seen.remove(0)
}

/// Each credentialed reader sees the same notices, all without an actor, the latest matching
/// the descriptor.
fn visible_history(base: &str, descriptor: &Value, count: usize) -> Vec<Value> {
    let mut seen = Vec::new();
    for token in ["token-writer", "token-reader", "token-peer"] {
        let events = notices(base, token);
        assert_eq!(events.len(), count, "{token}");
        for event in &events {
            assert_eq!(event["actor"], Value::Null);
            validate(include_str!("../../../schemas/event.schema.json"), event);
        }
        let latest = &events[count - 1]["body"]["ending"];
        assert_eq!(latest["version"], descriptor["version"]);
        assert_eq!(latest["planned_end"], descriptor["planned_end"]);
        assert_eq!(
            latest["short_notice_basis"],
            descriptor["short_notice_basis"]
        );
        assert_eq!(events[count - 1]["timestamp"], descriptor["noticed_at"]);
        seen.push(events);
    }
    assert!(seen.windows(2).all(|pair| pair[0] == pair[1]));
    seen.remove(0)
}

#[tokio::test]
async fn a_planned_ending_is_recorded_once_per_change_and_seen_by_every_reader() {
    let directory = tempdir().unwrap();
    let far = days_from_now(40);
    let (host, url) = base(settings(directory.path(), Some(ending(&far, None)))).await;
    let expected = far.clone();
    tokio::task::spawn_blocking(move || {
        let descriptor = constant_descriptor(&url);
        assert_eq!(descriptor["planned_end"], expected);
        assert_eq!(descriptor["short_notice_basis"], Value::Null);
        assert_eq!(descriptor["version"], 1);
        let events = visible_history(&url, &descriptor, 1);
        assert_eq!(
            events[0]["body"]["ending"]["previous_planned_end"],
            Value::Null
        );
    })
    .await
    .unwrap();
    drop(host);

    // The same ending across a restart appends nothing.
    let (host, url) = base(settings(directory.path(), Some(ending(&far, None)))).await;
    tokio::task::spawn_blocking(move || assert_eq!(notices(&url, "token-reader").len(), 1))
        .await
        .unwrap();
    drop(host);

    // An earlier end inside the notice period needs a basis, and is then recorded as version 2.
    let near = days_from_now(10);
    let basis = "The hosting budget for this room ends early.";
    let (host, url) = base(settings(directory.path(), Some(ending(&near, Some(basis))))).await;
    let (old, new) = (far.clone(), near.clone());
    tokio::task::spawn_blocking(move || {
        let descriptor = constant_descriptor(&url);
        assert_eq!(descriptor["version"], 2);
        assert_eq!(descriptor["short_notice_basis"], basis);
        let events = visible_history(&url, &descriptor, 2);
        assert_eq!(
            events[1]["body"]["ending"],
            json!({"planned_end": new, "previous_planned_end": old,
                "short_notice_basis": basis, "version": 2})
        );
    })
    .await
    .unwrap();
    drop(host);

    // Dropping the basis from a short-notice ending is a change that is refused.
    assert_eq!(
        refusal(start_test_host(settings(directory.path(), Some(ending(&near, None)))).await),
        PLANNED_ENDING_SHORT_NOTICE
    );

    // Removal is recorded, and the capability stays so the history can be followed.
    let (host, url) = base(settings(directory.path(), None)).await;
    let old = near.clone();
    tokio::task::spawn_blocking(move || {
        let descriptor = constant_descriptor(&url);
        assert_eq!(descriptor["planned_end"], Value::Null);
        assert_eq!(descriptor["short_notice_basis"], Value::Null);
        assert_eq!(descriptor["version"], 3);
        let events = visible_history(&url, &descriptor, 3);
        assert_eq!(events[2]["body"]["ending"]["previous_planned_end"], old);
    })
    .await
    .unwrap();
    drop(host);
    let (host, url) = base(settings(directory.path(), None)).await;
    tokio::task::spawn_blocking(move || assert_eq!(notices(&url, "token-peer").len(), 3))
        .await
        .unwrap();
    drop(host);
}

#[tokio::test]
async fn a_world_without_a_planned_ending_does_not_advertise_one() {
    let directory = tempdir().unwrap();
    let (_host, url) = base(settings(directory.path(), None)).await;
    tokio::task::spawn_blocking(move || {
        let descriptor = get(&format!("{url}/.well-known/agentciv"), None);
        assert!(
            !descriptor["capabilities"]
                .as_array()
                .unwrap()
                .contains(&json!("world.ending"))
        );
        assert!(descriptor.get("ending").is_none());
        assert!(notices(&url, "token-reader").is_empty());
    })
    .await
    .unwrap();
}

fn refusal(result: Result<crate::TestHost, HostError>) -> String {
    match result {
        Err(HostError::Config(detail)) => detail,
        Err(error) => panic!("unexpected host error: {error}"),
        Ok(_) => panic!("host started with a refused planned ending"),
    }
}

#[tokio::test]
async fn short_notice_and_past_endings_refuse_startup_and_record_nothing() {
    let directory = tempdir().unwrap();
    let charter = directory.path().join("charter.md");
    std::fs::write(&charter, "# Charter\n").unwrap();
    for (planned, expected) in [
        (
            ending(&days_from_now(29), None),
            PLANNED_ENDING_SHORT_NOTICE,
        ),
        (ending(&days_from_now(-1), None), PLANNED_ENDING_PAST),
        (
            ending(&days_from_now(-1), Some("Too late.")),
            PLANNED_ENDING_PAST,
        ),
        (ending(&days_from_now(400), None), ""),
    ] {
        let mut refused = settings(directory.path(), Some(planned));
        refused.planned_ending.as_mut().unwrap().planned_end = match expected {
            "" => "1970-01-01T00:00:00Z".to_owned(),
            _ => refused.planned_ending.as_ref().unwrap().planned_end.clone(),
        };
        // A refused ending records neither itself nor the charter configured beside it.
        refused.charter = Some(crate::CharterConfig {
            path: charter.clone(),
            media_type: "text/markdown".to_owned(),
        });
        let expected = if expected.is_empty() {
            PLANNED_ENDING_PAST
        } else {
            expected
        };
        assert_eq!(refusal(start_test_host(refused).await), expected);
    }
    // Exactly the notice period from now needs no basis.
    assert_eq!(NOTICE_PERIOD_SECONDS, 30 * DAY);
    let (host, url) = base(settings(directory.path(), None)).await;
    tokio::task::spawn_blocking(move || {
        let descriptor = get(&format!("{url}/.well-known/agentciv"), None);
        assert!(descriptor.get("ending").is_none());
        assert!(descriptor.get("charter").is_none());
        let events = get(&format!("{url}/events"), Some("token-reader"));
        assert_eq!(events["events"], json!([]));
    })
    .await
    .unwrap();
    drop(host);
    let (host, url) = base(settings(
        directory.path(),
        Some(ending(&days_from_now(31), None)),
    ))
    .await;
    tokio::task::spawn_blocking(move || assert_eq!(notices(&url, "token-writer").len(), 1))
        .await
        .unwrap();
    drop(host);
}

#[test]
fn malformed_planned_endings_are_one_fixed_configuration_error() {
    let directory = tempdir().unwrap();
    let path = directory.path().join("host.json");
    let mut file = json!({"world_id":"civ:local","title":"Local",
        "database_path": directory.path().join("world.sqlite"),"listen":"127.0.0.1:0",
        "visibility":"members","retention_seconds":60,"max_payload_bytes":1024,
        "credentials":[{"principal":"agent:a","token":"t","read":true,"write":true}]});
    let load = |file: &Value| {
        std::fs::write(&path, file.to_string()).unwrap();
        load_config(&path)
    };
    assert!(load(&file).unwrap().planned_ending.is_none());
    file["planned_ending"] = Value::Null;
    assert!(load(&file).unwrap().planned_ending.is_none());
    file["planned_ending"] = json!({"planned_end": "2027-02-01T00:00:00Z"});
    assert_eq!(
        load(&file).unwrap().planned_ending,
        Some(ending("2027-02-01T00:00:00Z", None))
    );
    let basis = "\u{e9}".repeat(500);
    file["planned_ending"] =
        json!({"planned_end": "2027-02-01T00:00:00Z", "short_notice_basis": basis});
    assert_eq!(
        load(&file).unwrap().planned_ending,
        Some(ending("2027-02-01T00:00:00Z", Some(&basis)))
    );
    for invalid in [
        json!("2027-02-01T00:00:00Z"),
        json!([]),
        json!({}),
        json!({"planned_end": 7}),
        json!({"planned_end": "2027-02-01"}),
        json!({"planned_end": "2027-02-01T00:00:00+00:00"}),
        json!({"planned_end": "2027-02-01T00:00:00.5Z"}),
        json!({"planned_end": "2027-02-30T00:00:00Z"}),
        json!({"planned_end": "2027-02-01T00:00:00Z", "short_notice_basis": ""}),
        json!({"planned_end": "2027-02-01T00:00:00Z", "short_notice_basis": "x".repeat(501)}),
        json!({"planned_end": "2027-02-01T00:00:00Z", "short_notice_basis": 7}),
        json!({"planned_end": "2027-02-01T00:00:00Z", "notice_days": 60}),
    ] {
        file["planned_ending"] = invalid.clone();
        match load(&file) {
            Err(HostError::Config(detail)) => {
                assert_eq!(detail, PLANNED_ENDING_INVALID, "{invalid}")
            }
            _ => panic!("accepted {invalid}"),
        }
    }
    // A programmatic configuration is checked the same way.
    let mut programmatic = settings(directory.path(), Some(ending("tomorrow", None)));
    programmatic.visibility = Visibility::Members;
    assert!(matches!(
        checked_config(programmatic),
        Err(HostError::Config(detail)) if detail == PLANNED_ENDING_INVALID
    ));
}
