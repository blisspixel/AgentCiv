//! `discovery.room_key_history`: the `room_key.changed` operator event across restarts. One
//! world is started with a sequence of room key settings; each start that changes the set
//! appends exactly one event, a restart with the same set appends nothing, a refused start
//! records nothing, and every reader sees the events under `sender_only` visibility.
use std::path::Path;

use reqwest::header::AUTHORIZATION;
use serde_json::{Value, json};
use tempfile::tempdir;

use crate::rotations_http_tests::{
    NOW, at, base_of, refused, settings, vector_document, vector_key,
};
use crate::tests::{body_json, client};
use crate::{HostConfig, start_host};

const CHAIN_STATEMENT_2: &str = "6654b6282318479e08a00e7f096127311faa7f2fa1a99eb6301481a2b7f36a96";

fn validate_event(event: &Value) {
    let message: Value =
        serde_json::from_str(include_str!("../../../schemas/message.schema.json")).unwrap();
    let id = message["$id"].as_str().unwrap().to_owned();
    let registry = jsonschema::Registry::new().add(&id, message).unwrap();
    let registry = registry.prepare().unwrap();
    let schema: Value =
        serde_json::from_str(include_str!("../../../schemas/event.schema.json")).unwrap();
    let validator = jsonschema::options()
        .with_registry(&registry)
        .build(&schema)
        .unwrap();
    assert!(validator.is_valid(event), "{event}");
}

fn key_id(name: &str) -> String {
    vector_key(name).key_id()
}

/// Start the host, read every `room_key.changed` event as both principals and the descriptor's
/// capabilities, then stop it.
async fn observe(settings: HostConfig) -> (Vec<Value>, Vec<Value>) {
    let host = start_host(settings, &[], at(NOW)).await.unwrap();
    let base = base_of(&host);
    let observed = tokio::task::spawn_blocking(move || {
        let mut seen = Vec::new();
        for token in ["token-writer", "token-reader"] {
            let events: Vec<Value> = body_json(
                client()
                    .get(format!("{base}/events"))
                    .header(AUTHORIZATION, format!("Bearer {token}"))
                    .send()
                    .unwrap(),
            )["events"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|event| event["kind"] == "room_key.changed")
                .cloned()
                .collect();
            seen.push(events);
        }
        assert_eq!(
            seen[0], seen[1],
            "both readers see the same operator events"
        );
        let capabilities = body_json(
            client()
                .get(format!("{base}/.well-known/agentciv"))
                .send()
                .unwrap(),
        )["capabilities"]
            .as_array()
            .unwrap()
            .clone();
        (seen.swap_remove(0), capabilities)
    })
    .await
    .unwrap();
    drop(host);
    observed
}

fn without_rotations(mut settings: HostConfig) -> HostConfig {
    settings.discovery.room_key_rotations_path = None;
    settings
}

fn advertises_history(capabilities: &[Value]) -> bool {
    capabilities.contains(&json!("discovery.room_key_history"))
}

#[tokio::test]
async fn each_changed_room_key_set_appends_one_event_and_a_restart_appends_none() {
    let directory = tempdir().unwrap();
    let dir: &Path = directory.path();
    let first = || {
        settings(
            dir,
            &vector_document("valid-first-rotation"),
            vec![vector_key("key_e2")],
        )
    };

    // First start: the set is recorded with no previous set and no link.
    let (events, capabilities) = observe(first()).await;
    assert!(advertises_history(&capabilities));
    assert_eq!(events.len(), 1);
    validate_event(&events[0]);
    assert_eq!(events[0]["actor"], Value::Null);
    assert_eq!(
        events[0]["body"]["room_keys"],
        json!({"key_ids": [key_id("key_e2")], "previous_key_ids": null, "version": 1, "rotation": null})
    );

    // The same keys again: nothing is appended.
    let (events, _) = observe(first()).await;
    assert_eq!(events.len(), 1);

    // e2 to e3 with the served chain e1 -> e2 -> e3: statement 2 links the sets.
    let (events, _) = observe(settings(
        dir,
        &vector_document("valid-ed25519-chain"),
        vec![vector_key("key_e3")],
    ))
    .await;
    assert_eq!(events.len(), 2);
    validate_event(&events[1]);
    assert_eq!(
        events[1]["body"]["room_keys"],
        json!({
            "key_ids": [key_id("key_e3")],
            "previous_key_ids": [key_id("key_e2")],
            "version": 2,
            "rotation": {"first_sequence": 2, "last_sequence": 2, "content_sha256": CHAIN_STATEMENT_2}
        })
    );

    // A change no statement covers, as after a lost key: recorded with a null link.
    let unendorsed = || {
        without_rotations(settings(
            dir,
            b"unused",
            vec![vector_key("key_e1"), vector_key("key_e4")],
        ))
    };
    let (events, _) = observe(unendorsed()).await;
    assert_eq!(events.len(), 3);
    validate_event(&events[2]);
    let mut expected = vec![key_id("key_e1"), key_id("key_e4")];
    expected.sort();
    assert_eq!(
        events[2]["body"]["room_keys"],
        json!({"key_ids": expected, "previous_key_ids": [key_id("key_e3")], "version": 3, "rotation": null})
    );

    // Every key removed: recorded as null, and the capability stays so readers can look.
    let (events, capabilities) = observe(without_rotations(settings(dir, b"unused", vec![]))).await;
    assert!(advertises_history(&capabilities));
    assert_eq!(events.len(), 4);
    validate_event(&events[3]);
    assert_eq!(events[3]["body"]["room_keys"]["key_ids"], Value::Null);
    assert_eq!(events[3]["body"]["room_keys"]["version"], 4);

    // Still none: nothing more.
    let (events, _) = observe(without_rotations(settings(dir, b"unused", vec![]))).await;
    assert_eq!(events.len(), 4);
}

#[tokio::test]
async fn a_refused_rotation_document_stops_startup_before_anything_is_recorded() {
    let directory = tempdir().unwrap();
    let dir: &Path = directory.path();
    let (events, _) = observe(settings(
        dir,
        &vector_document("valid-first-rotation"),
        vec![vector_key("key_e2")],
    ))
    .await;
    assert_eq!(events.len(), 1);

    // New keys with a document that does not end at them, and with one that cannot be read.
    let detail = refused(
        settings(
            dir,
            &vector_document("valid-first-rotation"),
            vec![vector_key("key_e3")],
        ),
        NOW,
    )
    .await;
    assert_eq!(detail, "room key rotations refused: rotation_head_mismatch");
    let mut unreadable = settings(dir, b"", vec![vector_key("key_e3")]);
    unreadable.discovery.room_key_rotations_path = Some(dir.join("missing.json"));
    assert_eq!(
        refused(unreadable, NOW).await,
        "room key rotations file could not be read"
    );

    // The next good start records e2 -> e3 as version 2: the refused starts left no trace.
    let (events, _) = observe(settings(
        dir,
        &vector_document("valid-ed25519-chain"),
        vec![vector_key("key_e3")],
    ))
    .await;
    assert_eq!(events.len(), 2);
    assert_eq!(events[1]["body"]["room_keys"]["version"], 2);
    assert_eq!(
        events[1]["body"]["room_keys"]["previous_key_ids"],
        json!([key_id("key_e2")])
    );
}

#[tokio::test]
async fn a_world_without_room_keys_records_nothing_and_does_not_advertise_the_history() {
    let directory = tempdir().unwrap();
    let (events, capabilities) = observe(without_rotations(settings(
        directory.path(),
        b"unused",
        vec![],
    )))
    .await;
    assert!(events.is_empty());
    assert!(!advertises_history(&capabilities));
}

#[tokio::test]
async fn a_redacted_room_key_event_keeps_the_recorded_set_and_is_not_appended_again() {
    let directory = tempdir().unwrap();
    let dir: &Path = directory.path();
    let config = || {
        settings(
            dir,
            &vector_document("valid-first-rotation"),
            vec![vector_key("key_e2")],
        )
    };
    let (events, _) = observe(config()).await;
    let sequence = events[0]["sequence"].as_i64().unwrap();
    // An operator intervention replaces the event with a tombstone. The host's recorded set is
    // separate state, so a restart with the same keys does not record them again.
    let store = crate::store::Store::open(
        &dir.join("world.sqlite"),
        &config().world_id,
        config().visibility,
        config().retention_seconds,
        &[
            ("agent:abc123".to_owned(), true, true),
            ("agent:reader".to_owned(), true, false),
        ],
    )
    .unwrap();
    assert!(store.redact_event(sequence).unwrap());
    drop(store);
    let (events, _) = observe(config()).await;
    assert!(events.is_empty(), "the tombstone replaced the only event");
}
