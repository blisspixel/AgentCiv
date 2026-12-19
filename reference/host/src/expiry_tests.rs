//! `history.expiry`: deletion at the end of retention with an injected clock, the documented
//! `410 cursor_expired` answer for cursors that needed deleted history, continuity of
//! sequences, revisions, and checkpoints, the startup pass after a restart, and a control with
//! the setting off.
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering};

use reqwest::header::{AUTHORIZATION, CONTENT_TYPE};
use serde_json::{Value, json};
use tempfile::tempdir;

use crate::peers::Clock;
use crate::store::{
    CollaborateError, PrefixCondition, PrefixConditionError, ReadError, Store, SubmitError,
};
use crate::tests::{body_json, client, config};
use crate::{HostConfig, Visibility, start_host};

const WORLD: &str = "civ:local";
const WRITER: &str = "agent:abc123";
const READER: &str = "agent:reader";
const RETENTION: i64 = 60;

fn store(directory: &std::path::Path, visibility: Visibility) -> Store {
    Store::open(
        &directory.join("world.sqlite"),
        WORLD,
        visibility,
        RETENTION,
        &[
            (WRITER.to_owned(), true, true),
            (READER.to_owned(), true, false),
        ],
    )
    .expect("store")
}

fn message(id: &str) -> Vec<u8> {
    serde_json::to_vec(&json!({
        "protocol_version": "0.1-draft", "type": "message", "id": id, "world": WORLD,
        "from": WRITER, "to": [READER], "body": {"text": id}
    }))
    .expect("message")
}

fn sequences(page: &Value) -> Vec<i64> {
    page["events"]
        .as_array()
        .expect("events")
        .iter()
        .map(|event| event["sequence"].as_i64().expect("sequence"))
        .collect()
}

fn now() -> i64 {
    i64::try_from(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("time")
            .as_secs(),
    )
    .expect("seconds")
}

#[test]
fn expiry_is_half_open_and_cursors_before_the_horizon_report_it() {
    let directory = tempdir().expect("temp");
    let store = store(directory.path(), Visibility::Members);
    let before = store
        .read_page(READER, WORLD, None, true)
        .expect("empty page");
    let before_cursor = before["next_cursor"].as_str().expect("cursor").to_owned();
    for (index, at) in [(1, 1_000), (2, 1_000), (3, 1_030)] {
        store
            .submit_at(WRITER, WORLD, &message(&format!("message:{index}")), at)
            .expect("recorded");
    }
    // One second before the end of retention nothing is deleted.
    assert_eq!(store.expire(1_059).expect("pass"), 0);
    assert_eq!(store.event_count().expect("count"), 3);
    // At timestamp + retention the first two expire; the third is retained.
    assert_eq!(store.expire(1_060).expect("pass"), 2);
    assert_eq!(store.event_count().expect("count"), 1);
    // Repeating the pass at the same time changes nothing.
    assert_eq!(store.expire(1_060).expect("pass"), 0);

    // A fresh read starts at the earliest retained event.
    let fresh = store.read_page(READER, WORLD, None, true).expect("fresh");
    assert_eq!(sequences(&fresh), vec![3]);
    // The cursor from before the deleted events reports the horizon.
    match store.read_page(READER, WORLD, Some(&before_cursor), true) {
        Err(ReadError::HistoryExpired(through)) => assert_eq!(through, 2),
        other => panic!("expected history expiry, got {other:?}"),
    }
    // A cursor issued after the expiry keeps working, and so does a page boundary above it.
    let after = fresh["next_cursor"].as_str().expect("cursor").to_owned();
    assert_eq!(
        sequences(
            &store
                .read_page(READER, WORLD, Some(&after), true)
                .expect("tail")
        ),
        Vec::<i64>::new()
    );
    let empty_cursor = store.read_page(READER, WORLD, None, true).expect("again")["next_cursor"]
        .as_str()
        .expect("cursor")
        .to_owned();
    assert_eq!(empty_cursor, after, "an unchanged poll reuses its cursor");

    // Sequences continue above the horizon even when every event is gone.
    assert_eq!(store.expire(2_000).expect("pass"), 1);
    assert_eq!(store.event_count().expect("count"), 0);
    let receipt = store
        .submit_at(WRITER, WORLD, &message("message:4"), 2_000)
        .expect("recorded");
    assert_eq!(receipt["sequence"], 4);
    // The cursor issued at horizon 2 had already read sequence 3, so it loses nothing.
    assert_eq!(
        sequences(
            &store
                .read_page(READER, WORLD, Some(&after), true)
                .expect("tail")
        ),
        vec![4]
    );
    match store.read_page(READER, WORLD, Some(&before_cursor), true) {
        Err(ReadError::HistoryExpired(through)) => assert_eq!(through, 3),
        other => panic!("expected history expiry, got {other:?}"),
    }
}

#[test]
fn deletion_follows_sequence_order_and_retries_leave_with_their_window() {
    let directory = tempdir().expect("temp");
    let store = store(directory.path(), Visibility::Members);
    store
        .submit_at(WRITER, WORLD, &message("message:1"), 1_000)
        .expect("one");
    store
        .submit_at(WRITER, WORLD, &message("message:2"), 5_000)
        .expect("two");
    // An earlier timestamp behind a retained event waits: the deleted history stays a prefix.
    store
        .submit_at(WRITER, WORLD, &message("message:3"), 1_000)
        .expect("three");
    assert_eq!(store.expire(2_000).expect("pass"), 1);
    assert_eq!(
        sequences(&store.read_page(READER, WORLD, None, true).expect("page")),
        vec![2, 3]
    );
    // The retry window of message:1 has ended, so the same id with other bytes records anew.
    let mut changed: Value = serde_json::from_slice(&message("message:1")).expect("json");
    changed["body"]["text"] = json!("changed");
    let receipt = store
        .submit_at(
            WRITER,
            WORLD,
            &serde_json::to_vec(&changed).expect("bytes"),
            2_000,
        )
        .expect("new recording");
    assert_eq!(receipt["sequence"], 4);
    // Within its window a retry still conflicts.
    assert!(
        store
            .submit_at(WRITER, WORLD, &message("message:2"), 5_010)
            .is_ok()
    );
    assert!(matches!(
        store.submit_at(
            WRITER,
            WORLD,
            &serde_json::to_vec(&json!({"protocol_version": "0.1-draft", "type": "message",
                "id": "message:2", "world": WORLD, "from": WRITER, "body": {"text": "other"}}))
            .expect("bytes"),
            5_010
        ),
        Err(SubmitError::Conflict)
    ));
}

#[test]
fn a_backlog_larger_than_one_batch_is_deleted_in_one_pass() {
    let directory = tempdir().expect("temp");
    let store = store(directory.path(), Visibility::Members);
    let total = crate::store::EXPIRY_BATCH + 25;
    for index in 0..total {
        store
            .submit_at(WRITER, WORLD, &message(&format!("message:{index}")), 1_000)
            .expect("recorded");
    }
    assert_eq!(store.expire(1_060).expect("pass"), total);
    assert_eq!(store.event_count().expect("count"), 0);
}

#[test]
fn prefix_conditional_and_change_cursors_report_expired_history() {
    let directory = tempdir().expect("temp");
    let store = store(directory.path(), Visibility::Members);
    let start = now();
    store
        .submit(WRITER, WORLD, &message("message:1"))
        .expect("one");
    let prefix = store
        .read_prefix_page(WRITER, WORLD, None, true)
        .expect("prefix page");
    let cursor = prefix["next_cursor"].as_str().expect("cursor").to_owned();
    let digest = prefix["prefix_sha256"].as_str().expect("digest").to_owned();
    let changes = store
        .read_changes(READER, WORLD, None, true)
        .expect("changes")["next_cursor"]
        .as_str()
        .expect("cursor")
        .to_owned();
    // Before any expiry the conditional basis is current.
    let condition = PrefixCondition::Valid {
        sha256: digest,
        cursor: cursor.clone(),
    };
    store
        .submit_conditional(WRITER, WORLD, &message("message:2"), Some(&condition))
        .expect("conditional");
    let page = store
        .read_prefix_page(WRITER, WORLD, None, true)
        .expect("prefix page");
    let latest = PrefixCondition::Valid {
        sha256: page["prefix_sha256"].as_str().expect("digest").to_owned(),
        cursor: page["next_cursor"].as_str().expect("cursor").to_owned(),
    };
    let tail_changes = store
        .read_changes(READER, WORLD, Some(&changes), true)
        .expect("changes")["next_cursor"]
        .as_str()
        .expect("cursor")
        .to_owned();

    // Expire only the first event: both are retained until their own end of retention.
    store
        .submit_at(WRITER, WORLD, &message("message:3"), start + 10 * RETENTION)
        .expect("later");
    assert_eq!(store.expire(start + 5 * RETENTION).expect("pass"), 2);

    // A saved prefix that covered deleted history reports it before any digest comparison.
    match store.read_prefix_page(WRITER, WORLD, Some(&cursor), true) {
        Err(ReadError::HistoryExpired(through)) => assert_eq!(through, 2),
        other => panic!("expected history expiry, got {other:?}"),
    }
    match store.submit_conditional(WRITER, WORLD, &message("message:4"), Some(&latest)) {
        Err(SubmitError::Condition(PrefixConditionError::HistoryExpired(through))) => {
            assert_eq!(through, 2);
        }
        other => panic!("expected history expiry, got {other:?}"),
    }
    match store.collaborate_conditional(
        WRITER,
        true,
        WORLD,
        &artifact("submission:c", "artifact:c"),
        Some(&latest),
    ) {
        Err(CollaborateError::Condition(PrefixConditionError::HistoryExpired(2))) => {}
        other => panic!("expected history expiry, got {other:?}"),
    }
    // A change cursor that still needed a deleted row reports the same horizon; one that had
    // already read every deleted row resumes with the retained change.
    match store.read_changes(READER, WORLD, Some(&changes), true) {
        Err(ReadError::HistoryExpired(through)) => assert_eq!(through, 2),
        other => panic!("expected history expiry, got {other:?}"),
    }
    let tail = store
        .read_changes(READER, WORLD, Some(&tail_changes), true)
        .expect("tail");
    assert_eq!(tail["changes"].as_array().expect("changes").len(), 1);
    assert_eq!(tail["changes"][0]["event"]["sequence"], 3);
    // A fresh change stream and a fresh prefix start at the retained event.
    let fresh = store
        .read_changes(READER, WORLD, None, true)
        .expect("fresh");
    assert_eq!(fresh["changes"].as_array().expect("changes").len(), 1);
    assert_eq!(fresh["changes"][0]["event"]["sequence"], 3);
    let fresh_prefix = store
        .read_prefix_page(WRITER, WORLD, None, true)
        .expect("fresh prefix");
    assert_eq!(sequences(&fresh_prefix), vec![3]);
    let resumed = store
        .read_prefix_page(
            WRITER,
            WORLD,
            Some(fresh_prefix["next_cursor"].as_str().expect("cursor")),
            true,
        )
        .expect("resume after expiry");
    assert_eq!(sequences(&resumed), Vec::<i64>::new());
}

fn artifact(id: &str, artifact_id: &str) -> Vec<u8> {
    serde_json::to_vec(&json!({
        "protocol_version": "0.1-draft", "type": "artifact_revision", "id": id, "world": WORLD,
        "from": WRITER, "to": [READER], "artifact_id": artifact_id,
        "media_type": "text/plain", "body": {"text": id}
    }))
    .expect("artifact")
}

#[test]
fn revision_numbers_continue_and_citations_of_expired_revisions_are_unknown() {
    let directory = tempdir().expect("temp");
    let store = store(directory.path(), Visibility::Members);
    let first = store
        .collaborate(WRITER, true, WORLD, &artifact("submission:1", "artifact:a"))
        .expect("first");
    assert_eq!(first["revision"], 1);
    let second = store
        .collaborate(WRITER, true, WORLD, &artifact("submission:2", "artifact:a"))
        .expect("second");
    assert_eq!(second["revision"], 2);
    assert_eq!(store.expire(now() + 2 * RETENTION).expect("pass"), 2);

    let third = store
        .collaborate(WRITER, true, WORLD, &artifact("submission:3", "artifact:a"))
        .expect("third");
    assert_eq!(third["revision"], 3, "a revision number is never reused");
    assert_eq!(third["sequence"], 3);
    let objection = serde_json::to_vec(&json!({
        "protocol_version": "0.1-draft", "type": "objection", "id": "submission:o", "world": WORLD,
        "from": WRITER, "to": [READER], "target_from": WRITER, "artifact_id": "artifact:a",
        "revision": 1, "body": {"text": "too late"}
    }))
    .expect("objection");
    assert!(matches!(
        store.collaborate(WRITER, true, WORLD, &objection),
        Err(CollaborateError::UnknownTarget)
    ));
    let withdrawal = serde_json::to_vec(&json!({
        "protocol_version": "0.1-draft", "type": "withdrawal", "id": "submission:w", "world": WORLD,
        "from": WRITER, "to": [READER], "target_from": WRITER, "artifact_id": "artifact:a",
        "revision": 2
    }))
    .expect("withdrawal");
    assert!(matches!(
        store.collaborate(WRITER, true, WORLD, &withdrawal),
        Err(CollaborateError::UnknownTarget)
    ));
}

#[test]
fn checkpoints_keep_their_size_and_root_across_expiry() {
    let directory = tempdir().expect("temp");
    let store = store(directory.path(), Visibility::Members);
    for (index, at) in [(1, 1_000), (2, 1_000), (3, 9_000)] {
        store
            .submit_at(WRITER, WORLD, &message(&format!("message:{index}")), at)
            .expect("recorded");
    }
    let before = store.checkpoint(WORLD, None).expect("checkpoint");
    let proof_before = store.checkpoint(WORLD, Some(1)).expect("proof");
    assert_eq!(store.expire(2_000).expect("pass"), 2);
    let after = store.checkpoint(WORLD, None).expect("checkpoint");
    assert_eq!(after["tree_size"], 3);
    assert_eq!(after["root_hash_sha256"], before["root_hash_sha256"]);
    assert_eq!(
        store.checkpoint(WORLD, Some(1)).expect("proof")["consistency_proof"],
        proof_before["consistency_proof"]
    );
    store
        .submit_at(WRITER, WORLD, &message("message:4"), 9_000)
        .expect("recorded");
    assert_eq!(
        store.checkpoint(WORLD, None).expect("checkpoint")["tree_size"],
        4
    );
}

fn movable(start: i64) -> (Clock, Arc<AtomicI64>) {
    let time = Arc::new(AtomicI64::new(start));
    let reader = Arc::clone(&time);
    (Arc::new(move || reader.load(Ordering::SeqCst)), time)
}

fn settings(directory: &std::path::Path, enforce: bool) -> HostConfig {
    let mut settings = config(directory, Visibility::Members);
    settings.enforce_expiry = enforce;
    settings
}

fn base(host: &crate::TestHost) -> String {
    host.discovery
        .trim_end_matches("/.well-known/agentciv")
        .to_owned()
}

fn get(url: &str, token: Option<&str>) -> (u16, Value) {
    let request = client().get(url);
    let response = match token {
        Some(token) => request.header(AUTHORIZATION, format!("Bearer {token}")),
        None => request,
    }
    .send()
    .expect("response");
    let status = response.status().as_u16();
    (status, body_json(response))
}

fn post(base: &str, id: &str) -> Value {
    body_json(
        client()
            .post(format!("{base}/submit"))
            .header(AUTHORIZATION, "Bearer token-writer")
            .header(CONTENT_TYPE, "application/json")
            .body(message(id))
            .send()
            .expect("submit"),
    )
}

fn assert_world_schema(descriptor: &Value) {
    let schema: Value =
        serde_json::from_str(include_str!("../../../schemas/world.schema.json")).expect("schema");
    let validator = jsonschema::validator_for(&schema).expect("validator");
    assert!(validator.is_valid(descriptor), "{descriptor}");
}

#[tokio::test]
async fn a_restart_after_retention_deletes_at_startup_and_old_cursors_learn_the_gap() {
    let directory = tempdir().expect("temp");
    let (clock, _) = movable(now());
    let host = start_host(settings(directory.path(), true), &[], clock)
        .await
        .expect("host");
    let url = base(&host);
    let (cursor, first, saved) = tokio::task::spawn_blocking(move || {
        let (_, descriptor) = get(&format!("{url}/.well-known/agentciv"), None);
        assert_world_schema(&descriptor);
        assert!(
            descriptor["capabilities"]
                .as_array()
                .expect("capabilities")
                .contains(&json!("history.expiry"))
        );
        assert_eq!(
            descriptor["history"]["expiry"],
            json!({"max_delay_seconds": RETENTION})
        );
        let (_, empty) = get(&format!("{url}/events"), Some("token-reader"));
        let cursor = empty["next_cursor"].as_str().expect("cursor").to_owned();
        let (_, changes) = get(&format!("{url}/changes"), Some("token-reader"));
        let first = post(&url, "message:1");
        let (_, page) = get(&format!("{url}/events"), Some("token-reader"));
        assert_eq!(sequences(&page), vec![1]);
        let (_, prefix) = get(
            &format!("{url}/events?prefix=validate"),
            Some("token-writer"),
        );
        let saved = (
            changes["next_cursor"].as_str().expect("cursor").to_owned(),
            prefix["prefix_sha256"].as_str().expect("digest").to_owned(),
            prefix["next_cursor"].as_str().expect("cursor").to_owned(),
        );
        (cursor, first, saved)
    })
    .await
    .expect("first run");
    drop(host);

    // The operator restarts the host after the retention period; the startup pass runs
    // before anything is served.
    let (clock, _) = movable(now() + 2 * RETENTION);
    let host = start_host(settings(directory.path(), true), &[], clock)
        .await
        .expect("restart");
    let url = base(&host);
    tokio::task::spawn_blocking(move || {
        let (_, page) = get(&format!("{url}/events"), Some("token-reader"));
        assert_eq!(sequences(&page), Vec::<i64>::new());
        let (status, problem) = get(
            &format!("{url}/events?after={cursor}"),
            Some("token-reader"),
        );
        assert_eq!(status, 410);
        assert_eq!(problem["code"], "cursor_expired");
        assert_eq!(problem["status"], 410);
        assert_eq!(problem["history_expired"], true);
        assert_eq!(problem["expired_through_sequence"], first["sequence"]);
        let schema: Value =
            serde_json::from_str(include_str!("../../../schemas/problem.schema.json"))
                .expect("schema");
        assert!(
            jsonschema::validator_for(&schema)
                .expect("validator")
                .is_valid(&problem)
        );
        let (changes, digest, prefix) = saved;
        let (status, problem) = get(
            &format!("{url}/changes?after={changes}"),
            Some("token-reader"),
        );
        assert_eq!((status, &problem["history_expired"]), (410, &json!(true)));
        for endpoint in ["submit", "collaborate"] {
            let body = if endpoint == "submit" {
                message("message:conditional")
            } else {
                artifact("submission:conditional", "artifact:conditional")
            };
            let response = client()
                .post(format!("{url}/{endpoint}"))
                .header(AUTHORIZATION, "Bearer token-writer")
                .header(CONTENT_TYPE, "application/json")
                .header("AgentCiv-If-Prefix-Sha256", digest.as_str())
                .header("AgentCiv-If-Prefix-Cursor", prefix.as_str())
                .body(body)
                .send()
                .expect("conditional");
            assert_eq!(response.status().as_u16(), 410);
            let problem = body_json(response);
            assert_eq!(problem["code"], "cursor_expired");
            assert_eq!(problem["expired_through_sequence"], first["sequence"]);
        }
        let second = post(&url, "message:2");
        assert_eq!(second["sequence"], 2, "sequences are never reused");
    })
    .await
    .expect("second run");
}

#[tokio::test]
async fn with_enforcement_off_nothing_is_deleted_or_advertised() {
    let directory = tempdir().expect("temp");
    let (clock, _) = movable(now());
    let host = start_host(settings(directory.path(), false), &[], clock)
        .await
        .expect("host");
    let url = base(&host);
    let cursor = tokio::task::spawn_blocking(move || {
        let (_, empty) = get(&format!("{url}/events"), Some("token-reader"));
        post(&url, "message:1");
        empty["next_cursor"].as_str().expect("cursor").to_owned()
    })
    .await
    .expect("first run");
    drop(host);
    let (clock, _) = movable(now() + 100 * RETENTION);
    let host = start_host(settings(directory.path(), false), &[], clock)
        .await
        .expect("restart");
    let url = base(&host);
    tokio::task::spawn_blocking(move || {
        let (_, descriptor) = get(&format!("{url}/.well-known/agentciv"), None);
        assert!(
            !descriptor["capabilities"]
                .as_array()
                .expect("capabilities")
                .contains(&json!("history.expiry"))
        );
        assert!(descriptor["history"].get("expiry").is_none());
        let (status, page) = get(
            &format!("{url}/events?after={cursor}"),
            Some("token-reader"),
        );
        assert_eq!(status, 200);
        assert_eq!(sequences(&page), vec![1]);
    })
    .await
    .expect("second run");
}

#[test]
fn the_pass_interval_is_bounded_by_retention_and_one_hour() {
    assert_eq!(crate::store::pass_interval_seconds(0), 1);
    assert_eq!(crate::store::pass_interval_seconds(8), 8);
    assert_eq!(crate::store::pass_interval_seconds(86_400), 3_600);
}

#[test]
fn the_configuration_file_reads_enforce_expiry_and_defaults_it_off() {
    let directory = tempdir().expect("temp");
    let path = directory.path().join("host.json");
    let base = json!({
        "world_id": WORLD, "title": "Local", "database_path": "world.sqlite",
        "listen": "127.0.0.1:0", "visibility": "members", "retention_seconds": 60,
        "max_payload_bytes": 1024,
        "credentials": [{"principal": WRITER, "token": "token-writer", "read": true, "write": true}]
    });
    std::fs::write(&path, base.to_string()).expect("write");
    assert!(!crate::load_config(&path).expect("config").enforce_expiry);
    let mut on = base.clone();
    on["enforce_expiry"] = json!(true);
    std::fs::write(&path, on.to_string()).expect("write");
    assert!(crate::load_config(&path).expect("config").enforce_expiry);
    let mut wrong = base;
    wrong["enforce_expiry"] = json!("yes");
    std::fs::write(&path, wrong.to_string()).expect("write");
    assert!(crate::load_config(&path).is_err());
}

#[test]
fn the_example_descriptor_validates_and_each_half_alone_does_not() {
    let fixture: Value = serde_json::from_str(include_str!(
        "../../../conformance/fixtures/valid/world-history-expiry.json"
    ))
    .expect("fixture");
    assert_world_schema(&fixture);
    let schema: Value =
        serde_json::from_str(include_str!("../../../schemas/world.schema.json")).expect("schema");
    let validator = jsonschema::validator_for(&schema).expect("validator");
    let mut without_member = fixture.clone();
    without_member["history"]
        .as_object_mut()
        .expect("history")
        .remove("expiry");
    assert!(!validator.is_valid(&without_member));
    let mut without_capability = fixture;
    without_capability["capabilities"] = json!(["events.read", "messages.submit"]);
    assert!(!validator.is_valid(&without_capability));
}
