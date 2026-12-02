//! `events.changes`: the ordered change stream over the public interface and the store.
use crate::store::{ReadError, Store};
use crate::tests::{artifact, body_json, client, config, problem_code};
use crate::{Credential, Visibility, start_test_host};
use reqwest::header::{AUTHORIZATION, CONTENT_TYPE};
use serde_json::{Value, json};
use tempfile::tempdir;

fn get(base: &str, path: &str, token: Option<&str>) -> reqwest::blocking::Response {
    let mut request = client().get(format!("{base}{path}"));
    if let Some(token) = token {
        request = request.header(AUTHORIZATION, format!("Bearer {token}"));
    }
    request.send().unwrap()
}

fn page(base: &str, path: &str, token: &str) -> Value {
    let response = get(base, path, Some(token));
    assert_eq!(response.status(), 200, "{path}");
    assert_eq!(response.headers()["cache-control"], "no-store");
    body_json(response)
}

fn post(base: &str, token: &str, record: &Value) -> Value {
    let response = client()
        .post(format!("{base}/collaborate"))
        .header(AUTHORIZATION, format!("Bearer {token}"))
        .header(CONTENT_TYPE, "application/json")
        .body(record.to_string())
        .send()
        .unwrap();
    assert_eq!(response.status(), 200);
    body_json(response)
}

fn withdrawal(id: &str, revision: i64) -> Value {
    json!({"protocol_version":"0.1-draft","type":"withdrawal","id":id,"world":"civ:local",
        "from":"agent:abc123","artifact_id":"artifact:plan","target_from":"agent:abc123","revision":revision})
}

fn validate_change_page(value: &Value) {
    let schemas = [
        include_str!("../../../schemas/change-page.schema.json"),
        include_str!("../../../schemas/event.schema.json"),
        include_str!("../../../schemas/message.schema.json"),
    ];
    let mut registry = jsonschema::Registry::new();
    for source in &schemas[1..] {
        let schema: Value = serde_json::from_str(source).unwrap();
        let id = schema["$id"].as_str().unwrap().to_owned();
        registry = registry.add(&id, schema).unwrap();
    }
    let registry = registry.prepare().unwrap();
    let validator = jsonschema::options()
        .with_registry(&registry)
        .build(&serde_json::from_str::<Value>(schemas[0]).unwrap())
        .unwrap();
    assert!(validator.is_valid(value), "{value}");
}

#[tokio::test]
async fn withdrawal_after_a_cursor_is_seen_by_changes_and_not_by_events() {
    let directory = tempdir().unwrap();
    let host = start_test_host(config(directory.path(), Visibility::Addressed))
        .await
        .unwrap();
    let base = host
        .discovery
        .trim_end_matches("/.well-known/agentciv")
        .to_owned();
    tokio::task::spawn_blocking(move || {
        let descriptor = body_json(get(&base, "/.well-known/agentciv", None));
        assert!(
            descriptor["capabilities"]
                .as_array()
                .unwrap()
                .contains(&json!("events.changes"))
        );
        assert_eq!(
            descriptor["endpoints"]["changes"],
            format!("{base}/changes")
        );
        assert_eq!(descriptor["authentication"]["changes"], "bearer");

        let receipt = post(
            &base,
            "token-writer",
            &artifact("submission:one", "agent:abc123", &["agent:reader"]),
        );
        let events = page(&base, "/events", "token-reader");
        let changes = page(&base, "/changes", "token-reader");
        validate_change_page(&changes);
        assert_eq!(changes["changes"].as_array().unwrap().len(), 1);
        assert_eq!(changes["changes"][0]["change"], "recorded");
        let recorded = changes["changes"][0]["event"].clone();
        assert_eq!(recorded["id"], receipt["event_id"]);
        assert_eq!(changes["changes"][0]["changed_at"], recorded["timestamp"]);
        let event_cursor = events["next_cursor"].as_str().unwrap().to_owned();
        let change_cursor = changes["next_cursor"].as_str().unwrap().to_owned();

        let withdraw = withdrawal("submission:withdraw", 1);
        let first = post(&base, "token-writer", &withdraw);
        // A byte-identical retry returns the saved receipt and adds no change row.
        assert_eq!(post(&base, "token-writer", &withdraw), first);

        let after_events = page(
            &base,
            &format!("/events?after={event_cursor}"),
            "token-reader",
        );
        assert_eq!(after_events["events"], json!([]));
        let after = page(
            &base,
            &format!("/changes?after={change_cursor}"),
            "token-reader",
        );
        validate_change_page(&after);
        let entries = after["changes"].as_array().unwrap();
        assert_eq!(entries.len(), 1, "{after}");
        assert_eq!(entries[0]["change"], "withdrawn");
        let tombstone = &entries[0]["event"];
        assert_eq!(tombstone["id"], recorded["id"]);
        assert_eq!(tombstone["sequence"], recorded["sequence"]);
        assert_eq!(tombstone["timestamp"], recorded["timestamp"]);
        assert_eq!(tombstone["kind"], "artifact.withdrawn");
        assert_eq!(tombstone["body"], json!({}));

        // The full stream lists both rows in order; the recorded row now shows the tombstone,
        // so withdrawn content is never replayed.
        let full = page(&base, "/changes", "token-reader");
        let kinds: Vec<_> = full["changes"]
            .as_array()
            .unwrap()
            .iter()
            .map(|entry| entry["change"].clone())
            .collect();
        assert_eq!(kinds, [json!("recorded"), json!("withdrawn")]);
        assert_eq!(full["changes"][0]["event"]["body"], json!({}));
        // An unchanged boundary reuses its token.
        assert_eq!(
            page(
                &base,
                &format!("/changes?after={}", after["next_cursor"].as_str().unwrap()),
                "token-reader"
            )["next_cursor"],
            after["next_cursor"]
        );
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn hidden_changes_leave_no_entry_and_no_token_change() {
    let directory = tempdir().unwrap();
    let mut settings = config(directory.path(), Visibility::Addressed);
    settings.credentials.push(Credential {
        principal: "agent:peer".into(),
        token: Some("token-peer".to_owned()),
        read: true,
        write: true,
    });
    let host = start_test_host(settings).await.unwrap();
    let base = host
        .discovery
        .trim_end_matches("/.well-known/agentciv")
        .to_owned();
    tokio::task::spawn_blocking(move || {
        let start = page(&base, "/changes", "token-peer");
        let cursor = start["next_cursor"].as_str().unwrap().to_owned();
        post(
            &base,
            "token-writer",
            &artifact("submission:private", "agent:abc123", &["agent:reader"]),
        );
        post(
            &base,
            "token-writer",
            &withdrawal("submission:private-withdraw", 1),
        );
        let after = page(&base, &format!("/changes?after={cursor}"), "token-peer");
        assert_eq!(after["changes"], json!([]));
        assert_eq!(after["next_cursor"], json!(cursor));
        // The addressed reader sees both changes.
        let reader = page(&base, "/changes", "token-reader");
        assert_eq!(reader["changes"].as_array().unwrap().len(), 2);
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn change_cursors_fail_like_event_cursors_and_never_cross_feeds() {
    let directory = tempdir().unwrap();
    let mut settings = config(directory.path(), Visibility::Members);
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
    tokio::task::spawn_blocking(move || {
        let unauthenticated = get(&base, "/changes", None);
        assert_eq!(unauthenticated.status(), 401);
        assert!(unauthenticated.headers().contains_key("www-authenticate"));
        assert_eq!(
            problem_code(get(&base, "/changes", Some("token-writer-only"))),
            (403, "forbidden".into())
        );
        for query in ["?after=", "?after=unknown", "?after=a&after=b"] {
            assert_eq!(
                problem_code(get(
                    &base,
                    &format!("/changes{query}"),
                    Some("token-reader")
                )),
                (400, "invalid_cursor".into()),
                "{query}"
            );
        }
        let change_cursor = page(&base, "/changes", "token-reader")["next_cursor"]
            .as_str()
            .unwrap()
            .to_owned();
        let event_cursor = page(&base, "/events", "token-reader")["next_cursor"]
            .as_str()
            .unwrap()
            .to_owned();
        assert_eq!(
            problem_code(get(
                &base,
                &format!("/events?after={change_cursor}"),
                Some("token-reader")
            )),
            (400, "invalid_cursor".into())
        );
        assert_eq!(
            problem_code(get(
                &base,
                &format!("/changes?after={event_cursor}"),
                Some("token-reader")
            )),
            (400, "invalid_cursor".into())
        );
        assert_eq!(
            problem_code(get(
                &base,
                &format!("/changes?after={change_cursor}"),
                Some("token-writer")
            )),
            (403, "forbidden".into())
        );
        // A change cursor is not a prefix cursor for conditional submit.
        let response = client()
            .post(format!("{base}/submit"))
            .header(AUTHORIZATION, "Bearer token-writer")
            .header(CONTENT_TYPE, "application/json")
            .header(
                "AgentCiv-If-Prefix-Sha256",
                "25026c53a3a16970c241f98c3425d9523df83fa8b02f984288007a439a8ec101",
            )
            .header("AgentCiv-If-Prefix-Cursor", &change_cursor)
            .body(
                json!({"protocol_version":"0.1-draft","type":"message","id":"message:cond",
                    "world":"civ:local","from":"agent:abc123","to":["agent:reader"],"body":{}})
                .to_string(),
            )
            .send()
            .unwrap();
        assert_eq!(problem_code(response), (410, "cursor_expired".into()));
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn pagination_is_bounded_and_complete() {
    let directory = tempdir().unwrap();
    let host = start_test_host(config(directory.path(), Visibility::Members))
        .await
        .unwrap();
    let base = host
        .discovery
        .trim_end_matches("/.well-known/agentciv")
        .to_owned();
    tokio::task::spawn_blocking(move || {
        for index in 0..105 {
            let message = json!({"protocol_version":"0.1-draft","type":"message",
                "id":format!("message:{index}"),"world":"civ:local","from":"agent:abc123",
                "to":["agent:reader"],"body":{}});
            let response = client()
                .post(format!("{base}/submit"))
                .header(AUTHORIZATION, "Bearer token-writer")
                .header(CONTENT_TYPE, "application/json")
                .body(message.to_string())
                .send()
                .unwrap();
            assert_eq!(response.status(), 200);
        }
        let first = page(&base, "/changes", "token-reader");
        assert_eq!(first["changes"].as_array().unwrap().len(), 100);
        assert_eq!(first["has_more"], true);
        let second = page(
            &base,
            &format!("/changes?after={}", first["next_cursor"].as_str().unwrap()),
            "token-reader",
        );
        assert_eq!(second["changes"].as_array().unwrap().len(), 5);
        assert_eq!(second["has_more"], false);
        let sequences: Vec<_> = first["changes"]
            .as_array()
            .unwrap()
            .iter()
            .chain(second["changes"].as_array().unwrap())
            .map(|entry| entry["event"]["sequence"].as_i64().unwrap())
            .collect();
        assert_eq!(sequences, (1..=105).collect::<Vec<_>>());
    })
    .await
    .unwrap();
}

fn grants() -> Vec<(String, bool, bool)> {
    vec![
        ("agent:abc123".to_owned(), true, true),
        ("agent:reader".to_owned(), true, false),
    ]
}

fn message(id: &str) -> Vec<u8> {
    json!({"protocol_version":"0.1-draft","type":"message","id":id,"world":"civ:local",
        "from":"agent:abc123","to":["agent:reader"],"body":{}})
    .to_string()
    .into_bytes()
}

#[test]
fn redaction_policy_change_and_legacy_backfill_are_recorded() {
    let directory = tempdir().unwrap();
    let path = directory.path().join("world.sqlite");
    let store = Store::open(&path, "civ:local", Visibility::Members, 60, &grants()).unwrap();
    store
        .submit("agent:abc123", "civ:local", &message("message:1"))
        .unwrap();
    store
        .submit("agent:abc123", "civ:local", &message("message:2"))
        .unwrap();
    let before = store
        .read_changes("agent:reader", "civ:local", None, true)
        .unwrap();
    assert!(store.redact_event(1).unwrap());
    let cursor = before["next_cursor"].as_str().unwrap().to_owned();
    let after = store
        .read_changes("agent:reader", "civ:local", Some(&cursor), true)
        .unwrap();
    assert_eq!(after["changes"][0]["change"], "redacted");
    assert_eq!(after["changes"][0]["event"]["kind"], "event.redacted");
    assert!(matches!(
        store.read_changes("agent:reader", "civ:local", None, false),
        Err(ReadError::Forbidden)
    ));
    drop(store);

    // A narrower policy expires the reader's change cursor, as for event cursors.
    let narrowed = Store::open(&path, "civ:local", Visibility::SenderOnly, 60, &grants()).unwrap();
    assert!(matches!(
        narrowed.read_changes("agent:reader", "civ:local", Some(&cursor), true),
        Err(ReadError::Expired)
    ));
    // Simulate a history written before the change stream existed.
    narrowed.clear_changes_for_test().unwrap();
    drop(narrowed);
    let reopened = Store::open(&path, "civ:local", Visibility::Members, 60, &grants()).unwrap();
    let rebuilt = reopened
        .read_changes("agent:abc123", "civ:local", None, true)
        .unwrap();
    let rows: Vec<_> = rebuilt["changes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| (entry["change"].clone(), entry["event"]["sequence"].clone()))
        .collect();
    assert_eq!(
        rows,
        [
            (json!("recorded"), json!(1)),
            (json!("recorded"), json!(2)),
            (json!("redacted"), json!(1))
        ]
    );
    // Reopening again adds nothing.
    drop(reopened);
    let again = Store::open(&path, "civ:local", Visibility::Members, 60, &grants()).unwrap();
    assert_eq!(
        again
            .read_changes("agent:abc123", "civ:local", None, true)
            .unwrap()["changes"],
        rebuilt["changes"]
    );
}
