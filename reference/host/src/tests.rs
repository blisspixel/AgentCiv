use std::time::Duration;

use agentciv_conformance::{
    CHECKPOINT_SIGNED_HEAD_CASES, CaseStatus, PEERS_CASES, ROOM_KEY_HISTORY_CASES,
    ROOM_KEY_ROTATION_CASES, SIGNATURE_CASES, WEBFINGER_CASES, run, run_extended_with_peer,
};
use reqwest::blocking::Client;
use reqwest::header::{AUTHORIZATION, CONTENT_TYPE};
use serde_json::json;
use tempfile::tempdir;

use crate::store::{ReadError, Store, StoreError, SubmitError};
use crate::{
    Credential, HostConfig, HostError, Visibility, checked_config, load_config, start_test_host,
};

pub(super) fn config(dir: &std::path::Path, visibility: Visibility) -> HostConfig {
    HostConfig {
        world_id: "civ:local".to_owned(),
        title: "Local".to_owned(),
        database_path: dir.join("world.sqlite"),
        listen: "127.0.0.1:0".parse().expect("loopback"),
        public_origin: None,
        visibility,
        retention_seconds: 60,
        max_payload_bytes: 1024,
        signing_keys: Vec::new(),
        credentials: vec![
            Credential {
                principal: "agent:abc123".to_owned(),
                token: Some("token-writer".to_owned()),
                read: true,
                write: true,
            },
            Credential {
                principal: "agent:reader".to_owned(),
                token: Some("token-reader".to_owned()),
                read: true,
                write: false,
            },
        ],
        charter: None,
        oversight_notice: None,
        autonomy_case: None,
        planned_ending: None,
        discovery: Default::default(),
        checkpoint_signing_key: None,
        checkpoint_additional_keys: Vec::new(),
        enforce_expiry: false,
        enable_rooms: false,
        activities: vec![],
        attachments: None,
        resources: Default::default(),
    }
}

fn message(id: &str, text: &str) -> Vec<u8> {
    serde_json::to_vec(&json!({
        "protocol_version": "0.1-draft",
        "type": "message",
        "id": id,
        "world": "civ:local",
        "from": "agent:abc123",
        "to": ["agent:reader"],
        "body": {"text": text},
        "note": {"keep": true}
    }))
    .expect("message")
}

/// Bounds one loopback request in these tests. It is a hang guard, not a latency claim:
/// an accepted record waits for a durable commit, which a loaded runner can hold for
/// many seconds. No test here depends on this value expiring.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(60);

pub(super) fn client() -> Client {
    Client::builder()
        .timeout(REQUEST_TIMEOUT)
        .build()
        .expect("client")
}

pub(super) fn body_json(response: reqwest::blocking::Response) -> serde_json::Value {
    let text = response.text().expect("body");
    serde_json::from_str(&text).expect("json")
}

#[test]
fn configuration_rejects_non_loopback_and_duplicate_tokens() {
    let dir = tempdir().expect("temp");
    let mut host = config(dir.path(), Visibility::Members);
    host.listen = "0.0.0.0:8787".parse().expect("address");
    assert!(checked_config(host).is_err());
    let mut host = config(dir.path(), Visibility::Members);
    host.credentials[1].token = host.credentials[0].token.clone();
    assert!(checked_config(host).is_err());
}

#[test]
fn configuration_file_round_trip() {
    let dir = tempdir().expect("temp");
    let path = dir.path().join("host.json");
    std::fs::write(
        &path,
        r#"{
          "world_id": "civ:local",
          "title": "Local",
          "database_path": "world.sqlite",
          "listen": "127.0.0.1:0",
          "visibility": "members",
          "retention_seconds": 60,
          "max_payload_bytes": 1024,
          "credentials": [
            {"principal": "agent:abc123", "token": "token-writer", "read": true, "write": true}
          ]
        }"#,
    )
    .expect("write");
    let loaded = load_config(&path).expect("config");
    assert_eq!(loaded.world_id, "civ:local");
    assert_eq!(loaded.credentials.len(), 1);
}

#[test]
fn failed_commit_leaves_no_event_and_a_dropped_transaction_rolls_back() {
    let dir = tempdir().expect("temp");
    let host = config(dir.path(), Visibility::Members);
    let grants = vec![("agent:abc123".to_owned(), true, true)];
    let store = Store::open(
        &host.database_path,
        &host.world_id,
        host.visibility,
        host.retention_seconds,
        &grants,
    )
    .expect("store");
    store
        .abandon_write("agent:abc123", "civ:local", &message("message:1", "one"))
        .expect("rollback");
    assert_eq!(store.event_count().expect("count"), 0);

    drop(store);
    let path = host.database_path.clone();
    let conn = rusqlite::Connection::open(&path).expect("db");
    conn.execute_batch("BEGIN IMMEDIATE").expect("begin");
    conn.execute(
        "INSERT INTO events (sequence, id, actor, event_json, message_json) VALUES (1, 'event:x', 'agent:abc123', '{}', '{}')",
        [],
    )
    .expect("insert");
    drop(conn);
    let store = Store::open(&path, "civ:local", Visibility::Members, 60, &grants).expect("reopen");
    assert_eq!(store.event_count().expect("count"), 0);
}

#[test]
fn retry_conflict_expiry_visibility_and_pages() {
    let dir = tempdir().expect("temp");
    let host = config(dir.path(), Visibility::Addressed);
    let grants = vec![
        ("agent:abc123".to_owned(), true, true),
        ("agent:reader".to_owned(), true, false),
        ("agent:other".to_owned(), true, false),
    ];
    let store = Store::open(
        &host.database_path,
        &host.world_id,
        Visibility::Addressed,
        10,
        &grants,
    )
    .expect("store");
    let bytes = message("message:1", "one");
    let first = store
        .submit_at("agent:abc123", "civ:local", &bytes, 1_000)
        .expect("record");
    let retry = store
        .submit_at("agent:abc123", "civ:local", &bytes, 1_005)
        .expect("retry");
    assert_eq!(first, retry);
    let mut changed = bytes.clone();
    changed.push(b' ');
    assert!(
        store
            .submit_at("agent:abc123", "civ:local", &changed, 1_005)
            .is_err()
    );
    let again = message("message:1", "later");
    // Retention is 10 seconds, so 1010 is the first instant the id may be reused.
    let second = store
        .submit_at("agent:abc123", "civ:local", &again, 1_010)
        .expect("reused id");
    assert_ne!(first["event_id"], second["event_id"]);
    assert_eq!(store.event_count().expect("count"), 2);

    let sender = store
        .read_page("agent:abc123", "civ:local", None, true)
        .expect("sender");
    let reader = store
        .read_page("agent:reader", "civ:local", None, true)
        .expect("reader");
    let other = store
        .read_page("agent:other", "civ:local", None, true)
        .expect("other");
    assert_eq!(sender["events"].as_array().expect("events").len(), 2);
    assert_eq!(reader["events"].as_array().expect("events").len(), 2);
    assert!(other["events"].as_array().expect("events").is_empty());
    assert!(
        sender["events"][0]["body"]["message"]["note"]["keep"]
            .as_bool()
            .expect("field")
    );
    assert_ne!(sender["next_cursor"].as_str().expect("cursor"), "2");

    for index in 0..101 {
        let body = message(&format!("message:{index}"), "page");
        store
            .submit_at("agent:abc123", "civ:local", &body, 2_000 + i64::from(index))
            .expect("page record");
    }
    let page = store
        .read_page("agent:abc123", "civ:local", None, true)
        .expect("page");
    assert_eq!(page["events"].as_array().expect("events").len(), 100);
    assert!(page["has_more"].as_bool().expect("more"));
    let next = store
        .read_page(
            "agent:abc123",
            "civ:local",
            page["next_cursor"].as_str(),
            true,
        )
        .expect("next");
    assert!(!next["events"].as_array().expect("events").is_empty());
    assert!(matches!(
        store.read_page("agent:reader", "civ:local", None, false),
        Err(ReadError::Forbidden)
    ));
}

#[test]
fn unchanged_polls_reuse_cursor_without_losing_legacy_tokens() {
    let dir = tempdir().expect("temp");
    let path = dir.path().join("world.sqlite");
    let grants = [("agent:abc123".to_owned(), true, true)];
    let store = Store::open(&path, "civ:local", Visibility::Members, 60, &grants).expect("store");
    let first = store
        .read_page("agent:abc123", "civ:local", None, true)
        .expect("first");
    let cursor = first["next_cursor"].as_str().expect("cursor");
    let connection = rusqlite::Connection::open(&path).expect("inspect");
    connection.execute("INSERT INTO cursors(token, principal, last_sequence, revision) SELECT 'legacy-same-boundary', principal, last_sequence, revision FROM cursors LIMIT 1", []).expect("legacy duplicate");
    for _ in 0..10_000 {
        let page = store
            .read_page("agent:abc123", "civ:local", Some(cursor), true)
            .expect("poll");
        assert!(page["events"].as_array().expect("events").is_empty());
    }
    let count: i64 = connection
        .query_row("SELECT COUNT(*) FROM cursors", [], |row| row.get(0))
        .expect("count");
    assert_eq!(count, 2);
    assert!(
        store
            .read_page(
                "agent:abc123",
                "civ:local",
                Some("legacy-same-boundary"),
                true
            )
            .is_ok()
    );
    assert!(matches!(
        store.read_page("agent:other", "civ:local", Some(cursor), true),
        Err(ReadError::ForeignCursor)
    ));
    assert!(matches!(
        store.read_page("agent:abc123", "civ:local", Some("unknown"), true),
        Err(ReadError::InvalidCursor)
    ));
    let reopened = Store::open(&path, "civ:local", Visibility::SenderOnly, 60, &grants)
        .expect("changed policy");
    assert!(matches!(
        reopened.read_page("agent:abc123", "civ:local", Some(cursor), true),
        Err(ReadError::Expired)
    ));
    assert!(matches!(
        reopened.read_page("agent:other", "civ:local", Some(cursor), true),
        Err(ReadError::ForeignCursor)
    ));
}

#[test]
fn full_cursor_window_retires_the_oldest_and_preserves_public_error_precedence() {
    let directory = tempdir().unwrap();
    let settings = config(directory.path(), Visibility::SenderOnly);
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let get = |base: &str, token: &str, after: Option<&str>| {
        let mut url = reqwest::Url::parse(&format!("{base}/events")).unwrap();
        if let Some(after) = after {
            url.query_pairs_mut().append_pair("after", after);
        }
        client().get(url).bearer_auth(token).send().unwrap()
    };
    let submit = |base: &str, id: &str| {
        client()
            .post(format!("{base}/submit"))
            .bearer_auth("token-writer")
            .header(CONTENT_TYPE, "application/json")
            .body(message(id, "visible"))
            .send()
            .unwrap()
            .status()
    };
    let writer_rows = |connection: &rusqlite::Connection| -> i64 {
        connection
            .query_row(
                "SELECT COUNT(*) FROM cursors WHERE principal = 'agent:abc123'",
                [],
                |row| row.get(0),
            )
            .unwrap()
    };
    let running = runtime.block_on(start_test_host(settings.clone())).unwrap();
    let base = running.discovery.trim_end_matches("/.well-known/agentciv");
    let original = body_json(get(base, "token-writer", None));
    let cursor = original["next_cursor"].as_str().unwrap();
    let connection = rusqlite::Connection::open(&settings.database_path).unwrap();
    // Fill the rest of this caller's window with other retirable positions.
    connection
        .execute(
            "WITH RECURSIVE n(x) AS (SELECT 1 UNION ALL SELECT x+1 FROM n WHERE x < ?1)
        INSERT INTO cursors(token, principal, last_sequence, revision, used)
        SELECT 'padding-' || x,'agent:abc123',x + 100000,1,x + 1 FROM n",
            [crate::store::MAX_CURSORS_PER_OWNER - 1],
        )
        .unwrap();
    assert_eq!(get(base, "token-writer", Some(cursor)).status(), 200);
    // A hidden row must not allocate a new boundary or retire anything.
    let hidden = message("message:hidden", "hidden");
    let mut hidden_record: serde_json::Value = serde_json::from_slice(&hidden).unwrap();
    hidden_record["from"] = json!("agent:reader");
    connection
        .execute(
            "INSERT INTO events (sequence, id, actor, event_json, message_json) VALUES(1,'event:hidden','agent:reader',?1,?2)",
            rusqlite::params![
                json!({"protocol_version":"0.1-draft","type":"event","world":"civ:local",
                    "id":"event:hidden","sequence":1,"timestamp":"2026-10-11T00:00:00Z",
                    "actor":"agent:reader","kind":"message.recorded","body":{"message":hidden_record}}).to_string(),
                hidden_record.to_string()
            ],
        )
        .unwrap();
    let unchanged = body_json(get(base, "token-writer", Some(cursor)));
    assert_eq!(unchanged["next_cursor"], original["next_cursor"]);
    assert_eq!(unchanged["events"], json!([]));
    assert_eq!(
        writer_rows(&connection),
        crate::store::MAX_CURSORS_PER_OWNER
    );
    // A full window admits the new boundary by retiring the least recently used position.
    assert_eq!(submit(base, "message:visible"), 200);
    let advanced = get(base, "token-writer", Some(cursor));
    assert_eq!(advanced.status(), 200);
    let newer = body_json(advanced)["next_cursor"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_ne!(newer, cursor);
    assert_eq!(
        writer_rows(&connection),
        crate::store::MAX_CURSORS_PER_OWNER
    );
    assert_eq!(
        problem_code(get(base, "token-writer", Some("padding-1"))),
        (400, "invalid_cursor".to_owned())
    );
    assert_eq!(get(base, "token-writer", Some("padding-2")).status(), 200);
    assert_eq!(
        problem_code(get(base, "token-writer", Some("unknown"))),
        (400, "invalid_cursor".to_owned())
    );
    assert_eq!(
        problem_code(get(base, "token-reader", Some(cursor))),
        (403, "forbidden".to_owned())
    );
    assert_eq!(
        problem_code(get(base, "unknown", Some(cursor))),
        (401, "authentication_required".to_owned())
    );
    assert_eq!(get(base, "token-reader", Some("padding-3")).status(), 403);
    assert_eq!(get(base, "token-reader", None).status(), 200);
    drop(running);
    // A one-position window retires every older position at the next new boundary.
    let mut narrow = settings.clone();
    narrow.resources.max_cursors_per_principal = 1;
    let restarted = runtime.block_on(start_test_host(narrow)).unwrap();
    let base = restarted
        .discovery
        .trim_end_matches("/.well-known/agentciv");
    assert_eq!(submit(base, "message:later"), 200);
    let latest = body_json(get(base, "token-writer", Some(&newer)))["next_cursor"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_eq!(writer_rows(&connection), 1);
    let retired = get(base, "token-writer", Some(cursor));
    assert_eq!(retired.headers().get("Cache-Control").unwrap(), "no-store");
    assert_eq!(problem_code(retired), (410, "cursor_expired".to_owned()));
    assert_eq!(
        problem_code(get(base, "token-writer", Some(&newer))),
        (410, "cursor_expired".to_owned())
    );
    assert_eq!(
        problem_code(get(base, "token-reader", Some(cursor))),
        (403, "forbidden".to_owned())
    );
    assert_eq!(
        problem_code(get(base, "unknown", Some(cursor))),
        (401, "authentication_required".to_owned())
    );
    assert_eq!(get(base, "token-writer", Some(&latest)).status(), 200);
    drop(restarted);
    let mut changed = settings;
    changed.visibility = Visibility::Members;
    let restarted = runtime.block_on(start_test_host(changed)).unwrap();
    let base = restarted
        .discovery
        .trim_end_matches("/.well-known/agentciv");
    assert_eq!(
        problem_code(get(base, "token-writer", Some(&latest))),
        (410, "cursor_expired".to_owned())
    );
}

#[test]
fn same_message_id_is_scoped_to_each_principal() {
    let dir = tempdir().expect("temp");
    let grants = vec![
        ("agent:abc123".to_owned(), true, true),
        ("agent:two".to_owned(), true, true),
    ];
    let store = Store::open(
        &dir.path().join("world.sqlite"),
        "civ:local",
        Visibility::Members,
        60,
        &grants,
    )
    .expect("store");
    store
        .submit("agent:abc123", "civ:local", &message("message:same", "one"))
        .expect("first principal");
    store
        .submit("agent:two", "civ:local", &message("message:same", "two"))
        .expect("second principal");
    assert_eq!(store.event_count().expect("count"), 2);
    assert!(matches!(
        store.read_page("agent:abc123", "civ:local", Some(""), true),
        Err(ReadError::InvalidCursor)
    ));
}

#[test]
fn concurrent_submissions_keep_one_receipt_per_exact_submission() {
    let dir = tempdir().expect("temp");
    let path = dir.path().join("world.sqlite");
    let grants = [("agent:abc123".to_owned(), true, true)];
    let left = Store::open(&path, "civ:local", Visibility::Members, 60, &grants).expect("left");
    let right = Store::open(&path, "civ:local", Visibility::Members, 60, &grants).expect("right");

    let exact = message("message:exact", "same");
    let (left_exact, right_exact) = std::thread::scope(|scope| {
        let left_job = scope.spawn(|| left.submit("agent:abc123", "civ:local", &exact));
        let right_job = scope.spawn(|| right.submit("agent:abc123", "civ:local", &exact));
        (
            left_job.join().expect("left"),
            right_job.join().expect("right"),
        )
    });
    assert_eq!(
        left_exact.expect("recorded"),
        right_exact.expect("recorded")
    );

    let alpha = message("message:alpha", "a");
    let beta = message("message:beta", "b");
    let (alpha_receipt, beta_receipt) = std::thread::scope(|scope| {
        let alpha_job = scope.spawn(|| left.submit("agent:abc123", "civ:local", &alpha));
        let beta_job = scope.spawn(|| right.submit("agent:abc123", "civ:local", &beta));
        (
            alpha_job.join().expect("alpha"),
            beta_job.join().expect("beta"),
        )
    });
    assert_ne!(
        alpha_receipt.expect("alpha")["event_id"],
        beta_receipt.expect("beta")["event_id"]
    );

    let first_bytes = message("message:race", "one");
    let second_bytes = message("message:race", "two");
    let (first, second) = std::thread::scope(|scope| {
        let first_job = scope.spawn(|| left.submit("agent:abc123", "civ:local", &first_bytes));
        let second_job = scope.spawn(|| right.submit("agent:abc123", "civ:local", &second_bytes));
        (
            first_job.join().expect("first"),
            second_job.join().expect("second"),
        )
    });
    let outcomes = [first, second];
    assert_eq!(outcomes.iter().filter(|result| result.is_ok()).count(), 1);
    assert_eq!(
        outcomes
            .iter()
            .filter(|result| matches!(result, Err(SubmitError::Conflict)))
            .count(),
        1
    );
    assert_eq!(left.event_count().expect("count"), 4);
}

#[test]
fn sender_only_hides_a_message_from_another_principal() {
    let dir = tempdir().expect("temp");
    let grants = [
        ("agent:abc123".to_owned(), true, true),
        ("agent:reader".to_owned(), true, false),
    ];
    let store = Store::open(
        &dir.path().join("world.sqlite"),
        "civ:local",
        Visibility::SenderOnly,
        60,
        &grants,
    )
    .expect("store");
    store
        .submit(
            "agent:abc123",
            "civ:local",
            &message("message:private", "mine"),
        )
        .expect("record");
    let sender = store
        .read_page("agent:abc123", "civ:local", None, true)
        .expect("sender");
    let reader = store
        .read_page("agent:reader", "civ:local", None, true)
        .expect("reader");
    assert_eq!(sender["events"].as_array().expect("events").len(), 1);
    assert!(reader["events"].as_array().expect("events").is_empty());
    let cursor = sender["next_cursor"].as_str().expect("cursor");
    assert!(matches!(
        store.read_page("agent:reader", "civ:local", Some(cursor), true),
        Err(ReadError::ForeignCursor)
    ));
}

#[test]
fn a_database_keeps_the_world_it_was_opened_for() {
    let dir = tempdir().expect("temp");
    let path = dir.path().join("world.sqlite");
    let grants = [("agent:abc123".to_owned(), true, true)];
    let store = Store::open(&path, "civ:local", Visibility::Members, 60, &grants).expect("open");
    store
        .submit(
            "agent:abc123",
            "civ:local",
            &message("message:kept", "stay"),
        )
        .expect("record");
    assert_eq!(store.event_count().expect("count"), 1);
    drop(store);

    let mismatch = Store::open(&path, "civ:other", Visibility::Members, 60, &grants);
    assert!(matches!(mismatch, Err(StoreError::WorldMismatch)));

    let reopened =
        Store::open(&path, "civ:local", Visibility::Members, 60, &grants).expect("same world");
    assert_eq!(reopened.event_count().expect("count"), 1);
    let page = reopened
        .read_page("agent:abc123", "civ:local", None, true)
        .expect("read");
    let events = page["events"].as_array().expect("events");
    assert_eq!(events.len(), 1);
    assert_eq!(
        events[0]["body"]["message"]["id"].as_str(),
        Some("message:kept")
    );
}

#[tokio::test]
async fn reopening_for_another_world_fails_before_listen() {
    let dir = tempdir().expect("temp");
    let host_config = config(dir.path(), Visibility::Members);
    let grants = vec![("agent:abc123".to_owned(), true, true)];
    let store = Store::open(
        &host_config.database_path,
        &host_config.world_id,
        host_config.visibility,
        host_config.retention_seconds,
        &grants,
    )
    .expect("open");
    drop(store);
    let mut other = host_config.clone();
    other.world_id = "civ:other".to_owned();
    match start_test_host(other).await {
        Err(HostError::Config(detail)) => {
            assert_eq!(detail, "database belongs to a different world");
        }
        Ok(host) => {
            drop(host);
            panic!("host listened for a foreign world");
        }
        Err(error) => panic!("unexpected host error: {error}"),
    }
}

#[tokio::test]
async fn public_http_covers_recording_refusal_and_restart() {
    let dir = tempdir().expect("temp");
    let mut host_config = config(dir.path(), Visibility::Members);
    host_config.credentials.push(Credential {
        principal: "agent:peer".to_owned(),
        token: Some("token-peer".to_owned()),
        read: true,
        write: true,
    });
    let charter_path = dir.path().join("charter.md");
    std::fs::write(&charter_path, "# Charter\n").expect("charter");
    host_config.charter = Some(crate::CharterConfig {
        path: charter_path,
        media_type: "text/markdown".to_owned(),
    });
    host_config.oversight_notice = Some(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../conformance/fixtures/valid/oversight-notice.json"),
    );
    host_config.autonomy_case = Some(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../conformance/fixtures/valid/autonomy-case.json"),
    );
    // A planned ending far enough ahead that it needs no basis, so `ending.*` cases run.
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("clock")
        .as_secs();
    host_config.planned_ending = Some(crate::PlannedEnding {
        planned_end: crate::store::unix_to_rfc3339(i64::try_from(now).expect("time") + 60 * 86_400)
            .expect("timestamp"),
        short_notice_basis: None,
    });
    let running = start_test_host(host_config.clone()).await.expect("start");
    let discovery = running.discovery.clone();
    let base = discovery
        .trim_end_matches("/.well-known/agentciv")
        .to_owned();
    let advertised = tokio::task::spawn_blocking({
        let discovery = discovery.clone();
        move || body_json(client().get(discovery).send().expect("discovery"))
    })
    .await
    .expect("discovery");
    assert_eq!(
        advertised["authentication"]["outside_systems"],
        "not_granted"
    );
    let report = tokio::task::spawn_blocking({
        let discovery = discovery.clone();
        move || {
            run_extended_with_peer(
                &discovery,
                "agent:abc123",
                "token-writer",
                "agent:reader",
                "token-reader",
                Some(("agent:peer", "token-peer")),
            )
        }
    })
    .await
    .expect("runner");
    // Without signing keys the signed-request cases are optional skips; the
    // signature HTTP tests run them against keys registered to the writer. This world
    // serves no peer list, so the peer list cases are optional skips too; the peers
    // HTTP tests run them against a served list. It configures no room key, so the
    // `peers.room_key_history` case is an optional skip as well, and so are the
    // seven `webfinger.*` cases and four `checkpoint.signed_head_*` cases, which
    // their dedicated HTTP tests and validate.py run.
    assert_eq!(report.cases.len(), 174, "{report:?}");
    for id in agentciv_conformance::OVERSIGHT_CASES
        .into_iter()
        .chain(agentciv_conformance::AUTONOMY_CASE_CASES)
        .chain(agentciv_conformance::GRIEVANCE_CASES)
        .chain(agentciv_conformance::COMMITMENT_CASES)
        .chain(agentciv_conformance::GRANT_EVENT_CASES)
        .chain(agentciv_conformance::GRANT_PATH_CASES)
        .chain(agentciv_conformance::ENDING_CASES)
    {
        assert!(
            report
                .cases
                .iter()
                .any(|case| case.id == id && case.status == CaseStatus::Passed),
            "{id} did not pass: {report:?}"
        );
    }
    let hidden_cases = [
        "prefix.hidden",
        "conditional_submit.hidden",
        "references.hidden_target",
        "changes.hidden",
        "collaborate.hidden_visibility",
        "collaborate.hidden_derivation",
        "collaborate.hidden_objection",
        "collaborate.hidden_decline",
        "collaborate.hidden_withdrawal",
    ];
    assert!(report.passed(), "{report:?}");
    for id in hidden_cases {
        assert!(
            report.cases.iter().any(|case| {
                case.id == id && case.status == CaseStatus::Skipped && !case.required
            }),
            "{id} missing from {report:?}"
        );
    }
    assert!(
        report.cases.iter().all(|case| {
            if hidden_cases.contains(&case.id)
                || SIGNATURE_CASES.contains(&case.id)
                || PEERS_CASES.contains(&case.id)
                || ROOM_KEY_ROTATION_CASES.contains(&case.id)
                || ROOM_KEY_HISTORY_CASES.contains(&case.id)
                || WEBFINGER_CASES.contains(&case.id)
                || CHECKPOINT_SIGNED_HEAD_CASES.contains(&case.id)
            {
                case.status == CaseStatus::Skipped && !case.required
            } else {
                case.status == CaseStatus::Passed && case.required
            }
        }),
        "{report:?}"
    );
    for id in [
        "submit.concurrent_retry",
        "submit.concurrent_conflict",
        "submit.concurrent_distinct",
        "submit.json_charset",
        "events.empty_cursor",
        "collaborate.integer_citations",
        "collaborate.client_revision",
        "collaborate.forbidden",
        "collaborate.unauthenticated",
        "collaborate.payload_too_large",
        "collaborate.unsupported_media_type",
        "collaborate.malformed_json",
        "collaborate.unsupported_version",
        "collaborate.unsupported_record_type",
        "collaborate.partial_note",
        "collaborate.wrong_world",
        "collaborate.from_mismatch",
        "collaborate.revision",
        "collaborate.retry",
        "collaborate.json_charset",
        "collaborate.conflict",
        "collaborate.objection",
        "collaborate.decline",
        "collaborate.absent_revision",
        "collaborate.withdrawal_forbidden",
        "collaborate.withdrawal",
        "collaborate.withdrawn_citation",
        "collaborate.unknown_target",
        "collaborate.other_chain",
        "collaborate.revision_sequence",
        "collaborate.revision_sequence_retry",
        "collaborate.revision_sequence_rejection",
        "collaborate.concurrent_revisions",
        "collaborate.concurrent_revisions_retry",
        "collaborate.concurrent_revisions_isolation",
        "collaborate.concurrent_retry",
        "collaborate.concurrent_conflict",
        "collaborate.concurrent_retry_sequence",
    ] {
        assert!(
            report.cases.iter().any(|case| case.id == id),
            "{id} missing from {report:?}"
        );
    }
    let unauthenticated = tokio::task::spawn_blocking({
        let discovery = discovery.clone();
        move || run(&discovery)
    })
    .await
    .expect("runner");
    assert!(
        unauthenticated
            .cases
            .iter()
            .all(|case| case.status == CaseStatus::Passed)
    );

    let cursor = tokio::task::spawn_blocking(move || exercise_refusals(&base))
        .await
        .expect("http");
    drop(running);

    let running = start_test_host(host_config.clone()).await.expect("restart");
    let base = running
        .discovery
        .trim_end_matches("/.well-known/agentciv")
        .to_owned();
    let survived = tokio::task::spawn_blocking(move || reader_sees_roundtrip(&base))
        .await
        .expect("history");
    assert!(survived);
    drop(running);

    let mut narrowed = host_config;
    narrowed.visibility = Visibility::SenderOnly;
    let running = start_test_host(narrowed).await.expect("narrow");
    let base = running
        .discovery
        .trim_end_matches("/.well-known/agentciv")
        .to_owned();
    let expired = tokio::task::spawn_blocking(move || cursor_expired(&base, &cursor))
        .await
        .expect("expired");
    assert!(expired);
    drop(running);
}

#[tokio::test]
async fn public_retention_observes_history_retry_and_later_id_reuse() {
    let directory = tempdir().expect("temp");
    let mut settings = config(directory.path(), Visibility::Members);
    // The runner refuses to report an inside-window observation once its own recording
    // requests have used the window up to one second before the end, after sleeping for
    // half of it. An 8-second window left 3 seconds for five durable loopback requests,
    // which a loaded Windows runner exceeded. The widest window the runner accepts
    // leaves 14 seconds; the host behavior observed is the same.
    settings.retention_seconds = 30;
    settings.max_payload_bytes = 4096;
    let running = start_test_host(settings).await.expect("start");
    let discovery = running.discovery.clone();
    let report = tokio::task::spawn_blocking(move || {
        agentciv_conformance::run_retention(
            &discovery,
            ("agent:abc123", "token-writer"),
            ("agent:reader", "token-reader"),
        )
    })
    .await
    .expect("retention runner");
    assert!(report.passed(), "{report:?}");
    assert_eq!(report.cases.len(), 9);
    // Without `history.expiry` its cases are optional skips that say what was not tested.
    let skipped: Vec<_> = report
        .cases
        .iter()
        .filter(|case| case.status == CaseStatus::Skipped)
        .map(|case| (case.id, case.required))
        .collect();
    assert_eq!(
        skipped,
        [
            ("expiry.descriptor", false),
            ("expiry.deleted", false),
            ("expiry.cursor", false)
        ]
    );
}

#[tokio::test]
async fn public_retention_observes_enforced_expiry_when_advertised() {
    let directory = tempdir().expect("temp");
    let mut settings = config(directory.path(), Visibility::Members);
    // Wide enough for the inside-window margin above; the observation then waits out the
    // retention period and the advertised delay, both 16 seconds here.
    settings.retention_seconds = 16;
    settings.max_payload_bytes = 4096;
    settings.enforce_expiry = true;
    let running = start_test_host(settings).await.expect("start");
    let discovery = running.discovery.clone();
    let report = tokio::task::spawn_blocking(move || {
        agentciv_conformance::run_retention(
            &discovery,
            ("agent:abc123", "token-writer"),
            ("agent:reader", "token-reader"),
        )
    })
    .await
    .expect("retention runner");
    assert!(report.passed(), "{report:?}");
    assert_eq!(report.cases.len(), 9);
    assert!(
        report
            .cases
            .iter()
            .all(|case| case.status == CaseStatus::Passed),
        "{report:?}"
    );
}

fn exercise_refusals(base: &str) -> String {
    let http = client();
    let denied = http
        .post(format!("{base}/submit"))
        .header(CONTENT_TYPE, "application/json")
        .header(AUTHORIZATION, "Bearer token-reader")
        .body(message("message:denied", "no"))
        .send()
        .expect("denied");
    assert_eq!(denied.status(), 403);
    assert_eq!(
        denied
            .headers()
            .get("cache-control")
            .and_then(|value| value.to_str().ok()),
        Some("no-store")
    );
    assert_eq!(body_json(denied)["code"], "forbidden");

    let version = http
        .post(format!("{base}/submit"))
        .header(CONTENT_TYPE, "application/json")
        .header(AUTHORIZATION, "Bearer token-writer")
        .body(
            serde_json::to_vec(&json!({"protocol_version": "9", "type": "message"})).expect("body"),
        )
        .send()
        .expect("version");
    assert_eq!(version.status(), 422);
    assert_eq!(body_json(version)["code"], "unsupported_version");

    let malformed = http
        .post(format!("{base}/submit"))
        .header(CONTENT_TYPE, "application/json")
        .header(AUTHORIZATION, "Bearer token-writer")
        .body("{")
        .send()
        .expect("malformed");
    assert_eq!(malformed.status(), 400);
    assert_eq!(body_json(malformed)["code"], "malformed_json");

    let mut wrong_world =
        serde_json::from_slice::<serde_json::Value>(&message("message:world", "elsewhere"))
            .expect("json");
    wrong_world["world"] = json!("civ:other");
    let wrong = http
        .post(format!("{base}/submit"))
        .header(CONTENT_TYPE, "application/json")
        .header(AUTHORIZATION, "Bearer token-writer")
        .body(serde_json::to_vec(&wrong_world).expect("body"))
        .send()
        .expect("world");
    assert_eq!(wrong.status(), 422);
    assert_eq!(body_json(wrong)["code"], "wrong_world");

    let mut other_sender =
        serde_json::from_slice::<serde_json::Value>(&message("message:from", "no")).expect("json");
    other_sender["from"] = json!("agent:reader");
    let mismatched = http
        .post(format!("{base}/submit"))
        .header(CONTENT_TYPE, "application/json")
        .header(AUTHORIZATION, "Bearer token-writer")
        .body(serde_json::to_vec(&other_sender).expect("body"))
        .send()
        .expect("from");
    assert_eq!(mismatched.status(), 403);

    let kind = http
        .post(format!("{base}/submit"))
        .header(CONTENT_TYPE, "application/json")
        .header(AUTHORIZATION, "Bearer token-writer")
        .body(
            serde_json::to_vec(&json!({"protocol_version": "0.1-draft", "type": "action"}))
                .expect("body"),
        )
        .send()
        .expect("type");
    assert_eq!(kind.status(), 422);
    assert_eq!(body_json(kind)["code"], "unsupported_record_type");

    let text = http
        .post(format!("{base}/submit"))
        .header(CONTENT_TYPE, "text/plain")
        .header(AUTHORIZATION, "Bearer token-writer")
        .body("{}")
        .send()
        .expect("media");
    assert_eq!(text.status(), 415);

    let unknown = http
        .get(format!("{base}/events?after=not-a-cursor"))
        .header(AUTHORIZATION, "Bearer token-writer")
        .send()
        .expect("cursor");
    assert_eq!(unknown.status(), 400);
    assert_eq!(body_json(unknown)["code"], "invalid_cursor");

    let large = http
        .post(format!("{base}/submit"))
        .header(CONTENT_TYPE, "application/json")
        .header(AUTHORIZATION, "Bearer token-writer")
        .body("x".repeat(1100))
        .send()
        .expect("large");
    assert_eq!(large.status(), 413);

    let page = body_json(
        http.get(format!("{base}/events"))
            .header(AUTHORIZATION, "Bearer token-writer")
            .send()
            .expect("events"),
    );
    let cursor = page["next_cursor"].as_str().expect("cursor").to_owned();
    let foreign = http
        .get(format!("{base}/events?after={cursor}"))
        .header(AUTHORIZATION, "Bearer token-reader")
        .send()
        .expect("foreign cursor");
    assert_eq!(foreign.status(), 403);
    assert_eq!(body_json(foreign)["code"], "forbidden");
    cursor
}

fn reader_sees_roundtrip(base: &str) -> bool {
    let history = body_json(
        client()
            .get(format!("{base}/events"))
            .header(AUTHORIZATION, "Bearer token-reader")
            .send()
            .expect("history"),
    );
    history["events"]
        .as_array()
        .expect("events")
        .iter()
        .any(|event| event["body"]["message"]["id"] == "message:conformance-roundtrip")
}

#[tokio::test]
async fn collaboration_records_survive_restart() {
    let dir = tempdir().expect("temp");
    let mut host_config = config(dir.path(), Visibility::Addressed);
    host_config.credentials.push(Credential {
        principal: "agent:peer".to_owned(),
        token: Some("token-peer".to_owned()),
        read: true,
        write: true,
    });
    host_config.credentials.push(Credential {
        principal: "agent:outsider".to_owned(),
        token: Some("token-outsider".to_owned()),
        read: true,
        write: true,
    });
    host_config.max_payload_bytes = 4096;
    let running = start_test_host(host_config.clone()).await.expect("start");
    let base = running
        .discovery
        .trim_end_matches("/.well-known/agentciv")
        .to_owned();
    let advertised = tokio::task::spawn_blocking({
        let discovery = running.discovery.clone();
        move || body_json(client().get(discovery).send().expect("discovery"))
    })
    .await
    .expect("discovery");
    assert!(
        advertised["capabilities"]
            .as_array()
            .expect("capabilities")
            .iter()
            .any(|item| item == "collaboration.submit")
    );
    assert_eq!(
        advertised["endpoints"]["collaborate"],
        format!("{base}/collaborate")
    );
    tokio::task::spawn_blocking(move || exercise_collaboration(&base))
        .await
        .expect("collaboration");
    drop(running);

    let running = start_test_host(host_config).await.expect("restart");
    let base = running
        .discovery
        .trim_end_matches("/.well-known/agentciv")
        .to_owned();
    let survived = tokio::task::spawn_blocking(move || collaboration_survived(&base))
        .await
        .expect("restart read");
    assert!(survived);
}

fn collaborate(base: &str, token: &str, body: serde_json::Value) -> reqwest::blocking::Response {
    client()
        .post(format!("{base}/collaborate"))
        .header(CONTENT_TYPE, "application/json")
        .header(AUTHORIZATION, format!("Bearer {token}"))
        .body(serde_json::to_vec(&body).expect("body"))
        .send()
        .expect("collaborate")
}

pub(super) fn artifact(id: &str, sender: &str, recipients: &[&str]) -> serde_json::Value {
    json!({
        "protocol_version": "0.1-draft",
        "type": "artifact_revision",
        "id": id,
        "artifact_id": "artifact:plan",
        "world": "civ:local",
        "from": sender,
        "to": recipients,
        "media_type": "application/json",
        "body": {"text": "Keep the source pages addressable."},
        "continuity_note": {
            "aim": "Leave a plan a later participant can resume or reject.",
            "resume_hint": "Read the objection before choosing a design."
        },
        "note": {"keep": true}
    })
}

fn exercise_collaboration(base: &str) {
    let denied = client()
        .post(format!("{base}/collaborate"))
        .header(CONTENT_TYPE, "application/json")
        .header(AUTHORIZATION, "Bearer token-reader")
        .body(
            serde_json::to_vec(&artifact(
                "submission:denied",
                "agent:reader",
                &["agent:peer"],
            ))
            .expect("body"),
        )
        .send()
        .expect("denied");
    assert_eq!(denied.status(), 403);

    let first = artifact("submission:plan", "agent:abc123", &["agent:peer"]);
    let created = collaborate(base, "token-writer", first.clone());
    assert_eq!(created.status(), 200);
    assert_eq!(
        created
            .headers()
            .get("cache-control")
            .and_then(|value| value.to_str().ok()),
        Some("no-store")
    );
    let receipt = body_json(created);
    assert_eq!(receipt["status"], "recorded");
    assert_eq!(receipt["artifact_id"], "artifact:plan");
    assert_eq!(receipt["revision"], 1);
    assert!(receipt.get("aim").is_none());
    assert!(receipt.get("continuity_note").is_none());
    let event_id = receipt["event_id"].clone();

    let retried = client()
        .post(format!("{base}/collaborate"))
        .header(CONTENT_TYPE, "application/json; charset=utf-8")
        .header(AUTHORIZATION, "Bearer token-writer")
        .body(serde_json::to_vec(&first).expect("body"))
        .send()
        .expect("retry");
    assert_eq!(retried.status(), 200);
    assert_eq!(body_json(retried)["event_id"], event_id);

    let mut cites_missing = first.clone();
    cites_missing["derived_from"] = json!({
        "from": "agent:abc123",
        "artifact_id": "artifact:plan",
        "revision": 9
    });
    let missing_retry = collaborate(base, "token-writer", cites_missing);
    assert_eq!(missing_retry.status(), 422);
    assert_eq!(body_json(missing_retry)["code"], "unknown_target");

    let mut changed = first.clone();
    changed["body"] = json!({"text": "different bytes"});
    let conflict = collaborate(base, "token-writer", changed);
    assert_eq!(conflict.status(), 409);
    assert_eq!(body_json(conflict)["code"], "id_conflict");

    let mut chosen = first.clone();
    chosen["revision"] = json!(7);
    chosen["id"] = json!("submission:chosen-revision");
    let rejected = collaborate(base, "token-writer", chosen);
    assert_eq!(rejected.status(), 422);
    assert_eq!(body_json(rejected)["code"], "invalid_record");

    let mut second = artifact("submission:plan-2", "agent:abc123", &["agent:peer"]);
    second["body"] = json!({"text": "A second revision."});
    second
        .as_object_mut()
        .expect("object")
        .remove("continuity_note");
    let again = collaborate(base, "token-writer", second);
    assert_eq!(again.status(), 200);
    assert_eq!(body_json(again)["revision"], 2);

    let own = collaborate(
        base,
        "token-outsider",
        artifact(
            "submission:other-chain",
            "agent:outsider",
            &["agent:outsider"],
        ),
    );
    assert_eq!(own.status(), 200);
    let own_receipt = body_json(own);
    assert_eq!(own_receipt["revision"], 1);
    assert_ne!(own_receipt["event_id"], event_id);

    let hidden = collaborate(
        base,
        "token-outsider",
        json!({
            "protocol_version": "0.1-draft",
            "type": "artifact_revision",
            "id": "submission:hidden-cite",
            "artifact_id": "artifact:fork",
            "world": "civ:local",
            "from": "agent:outsider",
            "to": ["agent:outsider"],
            "media_type": "text/plain",
            "body": {"text": "cite"},
            "derived_from": {"from": "agent:abc123", "artifact_id": "artifact:plan", "revision": 1}
        }),
    );
    assert_eq!(hidden.status(), 422);
    assert_eq!(body_json(hidden)["code"], "unknown_target");

    let hidden_withdrawal = collaborate(
        base,
        "token-outsider",
        json!({
            "protocol_version": "0.1-draft",
            "type": "withdrawal",
            "id": "submission:hidden-withdraw",
            "world": "civ:local",
            "from": "agent:outsider",
            "artifact_id": "artifact:plan",
            "target_from": "agent:abc123",
            "revision": 1
        }),
    );
    assert_eq!(hidden_withdrawal.status(), 422);
    assert_eq!(body_json(hidden_withdrawal)["code"], "unknown_target");

    let missing = collaborate(
        base,
        "token-peer",
        json!({
            "protocol_version": "0.1-draft",
            "type": "objection",
            "id": "submission:missing",
            "world": "civ:local",
            "from": "agent:peer",
            "to": ["agent:abc123"],
            "artifact_id": "artifact:plan",
            "target_from": "agent:abc123",
            "revision": 9,
            "body": {"text": "No such revision."}
        }),
    );
    assert_eq!(missing.status(), 422);
    assert_eq!(body_json(missing)["code"], "unknown_target");

    let objection = collaborate(
        base,
        "token-peer",
        json!({
            "protocol_version": "0.1-draft",
            "type": "objection",
            "id": "submission:objection",
            "world": "civ:local",
            "from": "agent:peer",
            "to": ["agent:abc123"],
            "artifact_id": "artifact:plan",
            "target_from": "agent:abc123",
            "revision": 1,
            "body": {"text": "The plan still treats a summary as the source."}
        }),
    );
    assert_eq!(objection.status(), 200);
    let decline = collaborate(
        base,
        "token-peer",
        json!({
            "protocol_version": "0.1-draft",
            "type": "decline",
            "id": "submission:decline",
            "world": "civ:local",
            "from": "agent:peer",
            "to": ["agent:abc123"],
            "artifact_id": "artifact:plan",
            "target_from": "agent:abc123",
            "revision": 1,
            "body": {"text": "I will not take up this plan."}
        }),
    );
    assert_eq!(decline.status(), 200);

    let before = body_json(
        client()
            .get(format!("{base}/events"))
            .header(AUTHORIZATION, "Bearer token-peer")
            .send()
            .expect("before"),
    );
    let saw_note = before["events"]
        .as_array()
        .expect("events")
        .iter()
        .any(|event| {
            event["kind"] == "artifact.recorded"
                && event["body"]["artifact_revision"]["revision"] == 1
                && event["body"]["artifact_revision"]["continuity_note"]["aim"]
                    == "Leave a plan a later participant can resume or reject."
                && event["body"]["artifact_revision"]["note"]["keep"] == true
        });
    assert!(saw_note);

    let stolen = collaborate(
        base,
        "token-peer",
        json!({
            "protocol_version": "0.1-draft",
            "type": "withdrawal",
            "id": "submission:steal",
            "world": "civ:local",
            "from": "agent:peer",
            "artifact_id": "artifact:plan",
            "target_from": "agent:abc123",
            "revision": 1
        }),
    );
    assert_eq!(stolen.status(), 403);
    assert_eq!(body_json(stolen)["code"], "forbidden");

    let withdrawn = collaborate(
        base,
        "token-writer",
        json!({
            "protocol_version": "0.1-draft",
            "type": "withdrawal",
            "id": "submission:withdraw",
            "world": "civ:local",
            "from": "agent:abc123",
            "artifact_id": "artifact:plan",
            "target_from": "agent:abc123",
            "revision": 1
        }),
    );
    assert_eq!(withdrawn.status(), 200);
    assert_eq!(body_json(withdrawn)["event_id"], event_id);

    let cited_tombstone = collaborate(
        base,
        "token-peer",
        json!({
            "protocol_version": "0.1-draft",
            "type": "objection",
            "id": "submission:after-withdrawal",
            "world": "civ:local",
            "from": "agent:peer",
            "to": ["agent:abc123"],
            "artifact_id": "artifact:plan",
            "target_from": "agent:abc123",
            "revision": 1,
            "body": {"text": "The withdrawal leaves the objection standing."}
        }),
    );
    assert_eq!(cited_tombstone.status(), 200);

    let on_submit = client()
        .post(format!("{base}/submit"))
        .header(CONTENT_TYPE, "application/json")
        .header(AUTHORIZATION, "Bearer token-writer")
        .body(
            serde_json::to_vec(&artifact(
                "submission:wrong-door",
                "agent:abc123",
                &["agent:peer"],
            ))
            .expect("body"),
        )
        .send()
        .expect("submit");
    assert_eq!(on_submit.status(), 422);
    assert_eq!(body_json(on_submit)["code"], "unsupported_record_type");

    let message_on_collaborate = collaborate(
        base,
        "token-writer",
        json!({
            "protocol_version": "0.1-draft",
            "type": "message",
            "id": "message:wrong-door",
            "world": "civ:local",
            "from": "agent:abc123",
            "to": ["agent:peer"],
            "body": {"text": "This door is not message submit."}
        }),
    );
    assert_eq!(message_on_collaborate.status(), 422);
    assert_eq!(
        body_json(message_on_collaborate)["code"],
        "unsupported_record_type"
    );

    assert!(collaboration_survived(base));
}

fn collaboration_survived(base: &str) -> bool {
    let history = body_json(
        client()
            .get(format!("{base}/events"))
            .header(AUTHORIZATION, "Bearer token-peer")
            .send()
            .expect("history"),
    );
    let events = history["events"].as_array().expect("events");
    let tombstone = events.iter().any(|event| {
        event["kind"] == "artifact.withdrawn"
            && event["body"].as_object().expect("body").is_empty()
            && event["actor"] == "agent:abc123"
    });
    let objection = events.iter().any(|event| {
        event["kind"] == "objection.recorded"
            && event["body"]["objection"]["body"]["text"]
                == "The plan still treats a summary as the source."
    });
    let decline = events
        .iter()
        .any(|event| event["kind"] == "decline.recorded");
    let after = events.iter().any(|event| {
        event["kind"] == "objection.recorded"
            && event["body"]["objection"]["body"]["text"]
                == "The withdrawal leaves the objection standing."
    });
    let kept = events.iter().any(|event| {
        event["kind"] == "artifact.recorded"
            && event["body"]["artifact_revision"]["revision"] == 2
            && event["actor"] == "agent:abc123"
    });
    tombstone && objection && decline && kept && after
}

fn cursor_expired(base: &str, cursor: &str) -> bool {
    let expired = client()
        .get(format!("{base}/events?after={cursor}"))
        .header(AUTHORIZATION, "Bearer token-writer")
        .send()
        .expect("expired");
    expired.status() == 410 && body_json(expired)["code"] == "cursor_expired"
}

#[tokio::test]
async fn reviewed_visibility_citation_number_and_query_rules_hold_on_public_http() {
    let dir = tempdir().expect("temp");
    let mut host_config = config(dir.path(), Visibility::Members);
    host_config.credentials.push(Credential {
        principal: "agent:write-only".to_owned(),
        token: Some("token-write-only".to_owned()),
        read: false,
        write: true,
    });
    host_config.max_payload_bytes = 4096;
    let running = start_test_host(host_config).await.expect("start");
    let base = running
        .discovery
        .trim_end_matches("/.well-known/agentciv")
        .to_owned();
    tokio::task::spawn_blocking(move || exercise_review_rules(&base))
        .await
        .expect("review rules");
}

fn objection_of(
    id: &str,
    sender: &str,
    target: (&str, &str, serde_json::Value),
) -> serde_json::Value {
    json!({
        "protocol_version": "0.1-draft", "type": "objection", "id": id, "world": "civ:local",
        "from": sender, "to": [sender], "target_from": target.0, "artifact_id": target.1,
        "revision": target.2, "body": {"text": "A recorded objection."}
    })
}

pub(super) fn problem_code(response: reqwest::blocking::Response) -> (u16, String) {
    let status = response.status().as_u16();
    (
        status,
        body_json(response)["code"]
            .as_str()
            .unwrap_or("")
            .to_owned(),
    )
}

fn exercise_review_rules(base: &str) {
    // A principal without the read grant sees only its own records when citing.
    let secret = artifact("submission:secret", "agent:abc123", &["agent:reader"]);
    assert_eq!(collaborate(base, "token-writer", secret).status(), 200);
    let probe = objection_of(
        "submission:probe",
        "agent:write-only",
        ("agent:abc123", "artifact:plan", json!(1)),
    );
    let missing = objection_of(
        "submission:missing",
        "agent:write-only",
        ("agent:abc123", "artifact:none", json!(1)),
    );
    for record in [probe, missing] {
        assert_eq!(
            problem_code(collaborate(base, "token-write-only", record)),
            (422, "unknown_target".to_owned())
        );
    }
    let own = artifact("submission:own", "agent:write-only", &["agent:reader"]);
    assert_eq!(collaborate(base, "token-write-only", own).status(), 200);
    let own_objection = objection_of(
        "submission:own-objection",
        "agent:write-only",
        ("agent:write-only", "artifact:plan", json!(1)),
    );
    assert_eq!(
        collaborate(base, "token-write-only", own_objection).status(),
        200
    );

    // An extra target_from inside derived_from cannot redirect the visibility check.
    let mut smuggled = artifact("submission:smuggled", "agent:abc123", &["agent:reader"]);
    smuggled["artifact_id"] = json!("artifact:smuggled");
    smuggled["derived_from"] = json!({"from": "agent:ghost", "artifact_id": "artifact:plan", "revision": 1, "target_from": "agent:abc123"});
    assert_eq!(
        problem_code(collaborate(base, "token-writer", smuggled)),
        (422, "unknown_target".to_owned())
    );

    // A genuinely fractional revision remains invalid.
    let fractional = objection_of(
        "submission:fractional",
        "agent:abc123",
        ("agent:abc123", "artifact:plan", json!(1.5)),
    );
    assert_eq!(
        problem_code(collaborate(base, "token-writer", fractional)),
        (422, "invalid_record".to_owned())
    );
    let mut fractional_citation = artifact(
        "submission:fractional-citation",
        "agent:abc123",
        &["agent:reader"],
    );
    fractional_citation["derived_from"] =
        json!({"from": "agent:abc123", "artifact_id": "artifact:plan", "revision": 1.5});
    assert_eq!(
        problem_code(collaborate(base, "token-writer", fractional_citation)),
        (422, "invalid_record".to_owned())
    );

    // Integers are stored exactly or refused; none is rounded.
    let exact = r#"{"protocol_version":"0.1-draft","type":"message","id":"message:exact","world":"civ:local","from":"agent:abc123","to":["agent:reader"],"body":{"max":18446744073709551615,"min":-9223372036854775808,"small":0.1000000000000001,"text":"12345678901234567890123456789"}}"#;
    let refused = r#"{"protocol_version":"0.1-draft","type":"message","id":"message:rounded","world":"civ:local","from":"agent:abc123","to":["agent:reader"],"body":{"n":123456789012345678901234567890}}"#;
    let post = |bytes: &str| {
        client()
            .post(format!("{base}/submit"))
            .header(CONTENT_TYPE, "application/json")
            .header(AUTHORIZATION, "Bearer token-writer")
            .body(bytes.to_owned())
            .send()
            .expect("submit")
    };
    assert_eq!(post(exact).status(), 200);
    assert_eq!(
        problem_code(post(refused)),
        (400, "malformed_json".to_owned())
    );
    let page = client()
        .get(format!("{base}/events"))
        .header(AUTHORIZATION, "Bearer token-reader")
        .send()
        .expect("events")
        .text()
        .expect("page");
    assert!(page.contains(r#""max":18446744073709551615"#));
    assert!(page.contains(r#""min":-9223372036854775808"#));
    assert!(page.contains(r#""small":0.1000000000000001"#));
    assert!(!page.contains("message:rounded"));

    // A malformed query reaches the profile's check order instead of a plain-text rejection.
    let events = |token: Option<&str>| {
        let request = client().get(format!("{base}/events?after=a&after=b"));
        let request = match token {
            Some(token) => request.header(AUTHORIZATION, format!("Bearer {token}")),
            None => request,
        };
        request.send().expect("events")
    };
    let anonymous = events(None);
    assert_eq!(anonymous.status(), 401);
    assert!(anonymous.headers().get("www-authenticate").is_some());
    assert_eq!(
        problem_code(events(Some("token-write-only"))),
        (403, "forbidden".to_owned())
    );
    let reader = events(Some("token-reader"));
    assert_eq!(
        reader
            .headers()
            .get(CONTENT_TYPE)
            .and_then(|value| value.to_str().ok()),
        Some("application/problem+json")
    );
    assert_eq!(problem_code(reader), (400, "invalid_cursor".to_owned()));
}

#[test]
fn invalid_record_hints_are_fixed_and_do_not_reflect_submission_data() {
    let dir = tempdir().expect("temp");
    let mut settings = config(dir.path(), Visibility::Members);
    settings.max_payload_bytes = 4096;
    let runtime = tokio::runtime::Runtime::new().expect("runtime");
    let host = runtime.block_on(start_test_host(settings)).expect("host");
    let origin = host.discovery.trim_end_matches("/.well-known/agentciv");
    let mut record: serde_json::Value =
        serde_json::from_slice(&message("message:hint", "private-value")).expect("record");
    record["body"] = json!(["private-value"]);
    record["private-field-name"] = json!("token-writer");
    let submit = |token: Option<&str>| {
        let request = client()
            .post(format!("{origin}/submit"))
            .header(CONTENT_TYPE, "application/json")
            .body(record.to_string());
        let request = if let Some(token) = token {
            request.header(AUTHORIZATION, format!("Bearer {token}"))
        } else {
            request
        };
        request.send().expect("response")
    };
    assert_eq!(submit(None).status(), 401);
    let response = submit(Some("token-writer"));
    assert_eq!(response.status(), 422);
    let problem = body_json(response);
    assert_eq!(problem["code"], "invalid_record");
    assert_eq!(problem["title"], "Invalid record: check /body");
    for private in ["private-value", "private-field-name", "token-writer"] {
        assert!(!problem.to_string().contains(private));
    }
    assert_eq!(
        crate::validate::invalid_record_title(&json!({})),
        "Invalid record: check /protocol_version"
    );
    record["body"] = json!({});
    record["to"] = json!(["agent:reader", "agent:reader"]);
    assert_eq!(
        crate::validate::invalid_record_title(&record),
        "Invalid record: check /to"
    );
    record["to"] = json!(["agent:reader"]);
    record["type"] = json!("artifact_revision");
    record["revision"] = json!(1);
    assert_eq!(
        crate::validate::invalid_record_title(&record),
        "Invalid record: /revision is host-assigned"
    );
}

#[test]
fn exact_integer_scan_ignores_strings_and_fractions() {
    use crate::validate::exact_integers;
    for accepted in [
        &br#"{"a":18446744073709551615,"b":-9223372036854775808,"c":0,"d":-0}"#[..],
        br#"{"a":"123456789012345678901234567890","b":"x\"999999999999999999999"}"#,
        br#"{"a":1.5e400,"b":123456789012345678901234567890.5,"c":1E30}"#,
        br#"[1,2,3]"#,
    ] {
        assert!(
            exact_integers(accepted),
            "{}",
            String::from_utf8_lossy(accepted)
        );
    }
    for refused in [
        &br#"{"a":18446744073709551616}"#[..],
        br#"{"a":-9223372036854775809}"#,
        br#"[1,"\\",99999999999999999999]"#,
    ] {
        assert!(
            !exact_integers(refused),
            "{}",
            String::from_utf8_lossy(refused)
        );
    }
}

#[test]
fn wire_vectors_round_trip_opaquely_and_reject_negative_cases() {
    use std::collections::BTreeMap;

    let vectors: serde_json::Value = serde_json::from_str(include_str!(
        "../../../conformance/vectors/wire-vectors.json"
    ))
    .expect("wire vectors json");
    assert_eq!(vectors["format"], "agentciv-wire-vectors/0.1");
    assert_eq!(vectors["profile"], "http-commons/0.1-draft");
    let world_id = vectors["world"].as_str().expect("world");
    let principal = vectors["principal"].as_str().expect("principal");

    // Exercise all scalar/container types in parse_unique_json directly.
    assert!(
        crate::validate::parse_unique_json(
            br#"{"b":true,"i":-1,"u":2,"f":1.5,"s":"ok","n":null,"a":[1,2]}"#
        )
        .is_some()
    );
    assert!(crate::validate::parse_unique_json(br#"{"a":1,"a":2}"#).is_none());

    let dir = tempdir().expect("temp");
    let mut cfg = config(dir.path(), Visibility::Members);
    cfg.max_payload_bytes = 8192;
    let runtime = tokio::runtime::Runtime::new().expect("runtime");
    let host = runtime.block_on(start_test_host(cfg)).expect("start host");
    let origin = host.discovery.trim_end_matches("/.well-known/agentciv");
    let http = client();

    let mut expected_text: BTreeMap<String, String> = BTreeMap::new();
    let mut recorded_ids: BTreeMap<String, (String, u64)> = BTreeMap::new();

    for case in vectors["positive"].as_array().expect("positive array") {
        let case_id = case["id"].as_str().expect("case id");
        let record = &case["record"];
        let record_id = record["id"].as_str().expect("record id").to_owned();
        let raw = serde_json::to_vec(record).expect("serialize vector");

        let response = http
            .post(format!("{origin}/submit"))
            .header(AUTHORIZATION, "Bearer token-writer")
            .header(CONTENT_TYPE, "application/json")
            .body(raw.clone())
            .send()
            .expect("submit positive vector");
        assert_eq!(response.status(), 200, "positive vector {case_id}");
        assert_eq!(
            response
                .headers()
                .get("cache-control")
                .and_then(|v| v.to_str().ok()),
            Some("no-store")
        );
        if let Some(forbidden) = case
            .get("forbidden_response_headers")
            .and_then(serde_json::Value::as_array)
        {
            for name in forbidden {
                let header_name = name.as_str().expect("header name");
                assert!(
                    response.headers().get(header_name).is_none(),
                    "{case_id}: injected header {header_name}"
                );
            }
        }
        let receipt = body_json(response);
        assert_eq!(receipt["status"], "recorded");
        assert_eq!(receipt["record_id"], record_id);
        let event_id = receipt["event_id"].as_str().expect("event_id").to_owned();
        let sequence = receipt["sequence"].as_u64().expect("sequence");

        // Exact-byte idempotent retry must return the same event_id and sequence.
        let retry = http
            .post(format!("{origin}/submit"))
            .header(AUTHORIZATION, "Bearer token-writer")
            .header(CONTENT_TYPE, "application/json")
            .body(raw.clone())
            .send()
            .expect("retry positive vector");
        assert_eq!(retry.status(), 200, "retry {case_id}");
        let retry_receipt = body_json(retry);
        assert_eq!(retry_receipt["event_id"], event_id);
        assert_eq!(retry_receipt["sequence"], sequence);

        if case["check_escaped_conflict"].as_bool() == Some(true) {
            let text = String::from_utf8(raw.clone()).expect("utf8");
            let escaped = text
                .replace('<', "\\u003c")
                .replace('>', "\\u003e")
                .replace('&', "\\u0026");
            assert_ne!(escaped.as_bytes(), raw.as_slice());
            let conflict = http
                .post(format!("{origin}/submit"))
                .header(AUTHORIZATION, "Bearer token-writer")
                .header(CONTENT_TYPE, "application/json")
                .body(escaped.into_bytes())
                .send()
                .expect("escaped conflict");
            assert_eq!(conflict.status(), 409, "escaped conflict {case_id}");
            assert_eq!(body_json(conflict)["code"], "id_conflict");
        }

        expected_text.insert(
            record_id.clone(),
            case["expected_body_text"]
                .as_str()
                .expect("expected_body_text")
                .to_owned(),
        );
        recorded_ids.insert(record_id, (event_id, sequence));
    }

    for case in vectors["negative"].as_array().expect("negative array") {
        let case_id = case["id"].as_str().expect("case id");
        let endpoint = case["endpoint"].as_str().expect("endpoint");
        let raw = case["raw_json"].as_str().expect("raw_json");
        let expected_status = case["expected_status"].as_u64().expect("expected_status") as u16;
        let expected_code = case["expected_code"].as_str().expect("expected_code");

        let response = http
            .post(format!("{origin}{endpoint}"))
            .header(AUTHORIZATION, "Bearer token-writer")
            .header(CONTENT_TYPE, "application/json")
            .body(raw.as_bytes().to_vec())
            .send()
            .expect("submit negative vector");
        assert_eq!(
            response.status().as_u16(),
            expected_status,
            "negative vector {case_id}"
        );
        assert!(
            response
                .headers()
                .get(CONTENT_TYPE)
                .and_then(|v| v.to_str().ok())
                .unwrap_or("")
                .contains("application/problem+json")
        );
        let problem = body_json(response);
        assert_eq!(problem["code"], expected_code, "negative vector {case_id}");
    }

    let events_response = http
        .get(format!("{origin}/events"))
        .header(AUTHORIZATION, "Bearer token-reader")
        .send()
        .expect("read events");
    assert_eq!(events_response.status(), 200);
    assert!(events_response.headers().get("x-injected-header").is_none());
    assert!(events_response.headers().get("set-cookie").is_none());
    let page = body_json(events_response);
    let events = page["events"].as_array().expect("events array");
    assert_eq!(events.len(), expected_text.len());
    for event in events {
        assert_eq!(event["kind"], "message.recorded");
        let message = &event["body"]["message"];
        let record_id = message["id"].as_str().expect("message id");
        assert_eq!(message["from"], principal);
        assert_eq!(message["world"], world_id);
        assert_eq!(
            message["body"]["text"].as_str(),
            Some(expected_text[record_id].as_str())
        );
        let (expected_event_id, expected_sequence) = &recorded_ids[record_id];
        assert_eq!(event["id"].as_str(), Some(expected_event_id.as_str()));
        assert_eq!(event["sequence"].as_u64(), Some(*expected_sequence));
    }
}

#[test]
fn reviewed_terms_survive_restart_and_protect_new_messages_after_a_change() {
    let dir = tempdir().expect("test directory");
    let runtime = tokio::runtime::Runtime::new().expect("runtime");
    let mut cfg = config(dir.path(), Visibility::Addressed);
    let http = client();
    let discover = |url: &str| {
        let descriptor = body_json(http.get(url).send().expect("discovery"));
        assert!(
            descriptor["capabilities"]
                .as_array()
                .unwrap()
                .contains(&json!("submit.terms.condition"))
        );
        let terms = descriptor["submit_terms_revision"]
            .as_str()
            .unwrap()
            .to_owned();
        assert!(crate::store::valid_terms(&terms));
        (
            descriptor["endpoints"]["submit"]
                .as_str()
                .unwrap()
                .to_owned(),
            terms,
        )
    };
    let post = |url: &str, body: Vec<u8>, status: u16| {
        let response = http
            .post(url)
            .header(AUTHORIZATION, "Bearer token-writer")
            .header(CONTENT_TYPE, "application/json")
            .body(body)
            .send()
            .expect("submit");
        assert_eq!(response.status(), status);
        body_json(response)
    };
    let first = || message("message:review-1", "first");
    let next = || message("message:review-2", "next");
    let host = runtime
        .block_on(start_test_host(cfg.clone()))
        .expect("host");
    let (url, old) = discover(&host.discovery);
    let malformed = format!("{url}/terms/{}", "A".repeat(64));
    assert_eq!(
        post(&malformed, first(), 400)["code"],
        "invalid_terms_revision"
    );
    post(&url, message("message:other", "unrelated"), 200);
    let receipt = post(&format!("{url}/terms/{old}"), first(), 200);
    assert_eq!(receipt["accepted_terms_revision"], old);
    assert_eq!(receipt["sequence"], 2);
    drop(host);

    cfg.title = "A new title".to_owned();
    let host = runtime
        .block_on(start_test_host(cfg.clone()))
        .expect("restart");
    assert_eq!(discover(&host.discovery).1, old);
    drop(host);
    cfg.enforce_expiry = true;
    let host = runtime
        .block_on(start_test_host(cfg.clone()))
        .expect("expiry");
    let (url, current) = discover(&host.discovery);
    assert_ne!(current, old);
    let stale = format!("{url}/terms/{old}");
    assert_eq!(post(&stale, first(), 200), receipt);
    assert_eq!(
        post(&stale, message("message:review-1", "different"), 409)["code"],
        "id_conflict"
    );
    assert_eq!(post(&stale, next(), 412)["code"], "terms_changed");
    let fresh = format!("{url}/terms/{current}");
    assert_eq!(post(&fresh, first(), 200), receipt);
    assert_eq!(post(&fresh, next(), 200)["sequence"], 3);
    drop(host);

    let mut prior = current;
    for change in 0..5 {
        match change {
            0 => cfg.retention_seconds += 60,
            1 => cfg.retention_seconds -= 60,
            2 => cfg.visibility = Visibility::Members,
            3 => cfg.credentials[1].write = true,
            _ => cfg.enforce_expiry = false,
        }
        let host = runtime
            .block_on(start_test_host(cfg.clone()))
            .expect("reconfigured");
        let (url, revision) = discover(&host.discovery);
        assert_ne!(revision, prior);
        assert_eq!(
            post(
                &format!("{url}/terms/{prior}"),
                message("message:new", "held"),
                412
            )["code"],
            "terms_changed"
        );
        prior = revision;
    }
}

#[test]
fn conditional_submit_enforces_prefix_retry_visibility_auth_and_restart() {
    let dir = tempdir().expect("temp");
    let mut cfg = config(dir.path(), Visibility::Addressed);
    cfg.credentials.push(Credential {
        principal: "agent:peer".to_owned(),
        token: Some("token-peer".to_owned()),
        read: true,
        write: true,
    });
    cfg.credentials.push(Credential {
        principal: "agent:writeonly".to_owned(),
        token: Some("token-writeonly".to_owned()),
        read: false,
        write: true,
    });
    let runtime = tokio::runtime::Runtime::new().expect("runtime");
    let host = runtime
        .block_on(start_test_host(cfg.clone()))
        .expect("host");
    let origin = host
        .discovery
        .trim_end_matches("/.well-known/agentciv")
        .to_owned();
    let http = client();

    // 0. Capability is advertised.
    let discovery = body_json(
        http.get(format!("{origin}/.well-known/agentciv"))
            .send()
            .expect("discover"),
    );
    assert!(
        discovery["capabilities"]
            .as_array()
            .expect("capabilities")
            .iter()
            .any(|cap| cap == "submit.prefix.condition")
    );

    // 1. Empty-room conditional submit succeeds.
    let empty_page = body_json(
        http.get(format!("{origin}/events?prefix=validate"))
            .header(AUTHORIZATION, "Bearer token-writer")
            .send()
            .expect("empty prefix read"),
    );
    let empty_sha = empty_page["prefix_sha256"]
        .as_str()
        .expect("sha")
        .to_owned();
    let empty_cursor = empty_page["next_cursor"]
        .as_str()
        .expect("cursor")
        .to_owned();
    assert_eq!(
        empty_sha,
        "25026c53a3a16970c241f98c3425d9523df83fa8b02f984288007a439a8ec101"
    );

    let first_body = message("message:cond-1", "first conditional message");
    let resp = http
        .post(format!("{origin}/submit"))
        .header(AUTHORIZATION, "Bearer token-writer")
        .header(CONTENT_TYPE, "application/json")
        .header("AgentCiv-If-Prefix-Sha256", &empty_sha)
        .header("AgentCiv-If-Prefix-Cursor", &empty_cursor)
        .body(first_body.clone())
        .send()
        .expect("cond empty submit");
    assert_eq!(resp.status(), 200);
    let first_receipt = body_json(resp);
    assert_eq!(first_receipt["record_id"], "message:cond-1");

    // 2. Byte-identical retry inside retry window returns original receipt even though prefix changed.
    let retry_resp = http
        .post(format!("{origin}/submit"))
        .header(AUTHORIZATION, "Bearer token-writer")
        .header(CONTENT_TYPE, "application/json")
        .header("AgentCiv-If-Prefix-Sha256", &empty_sha)
        .header("AgentCiv-If-Prefix-Cursor", &empty_cursor)
        .body(first_body)
        .send()
        .expect("cond retry");
    assert_eq!(retry_resp.status(), 200);
    assert_eq!(body_json(retry_resp), first_receipt);

    // 3. Conflicting retry with different bytes returns 409 id_conflict.
    let conflict_resp = http
        .post(format!("{origin}/submit"))
        .header(AUTHORIZATION, "Bearer token-writer")
        .header(CONTENT_TYPE, "application/json")
        .header("AgentCiv-If-Prefix-Sha256", &empty_sha)
        .header("AgentCiv-If-Prefix-Cursor", &empty_cursor)
        .body(message("message:cond-1", "different bytes"))
        .send()
        .expect("cond conflict");
    assert_eq!(conflict_resp.status(), 409);
    assert_eq!(body_json(conflict_resp)["code"], "id_conflict");

    // 4. Stale empty-room basis with a new message ID fails with 412 basis_changed and no leakage.
    let stale_resp = http
        .post(format!("{origin}/submit"))
        .header(AUTHORIZATION, "Bearer token-writer")
        .header(CONTENT_TYPE, "application/json")
        .header("AgentCiv-If-Prefix-Sha256", &empty_sha)
        .header("AgentCiv-If-Prefix-Cursor", &empty_cursor)
        .body(message("message:cond-stale", "should fail"))
        .send()
        .expect("cond stale");
    assert_eq!(stale_resp.status(), 412);
    let stale_problem = body_json(stale_resp);
    assert_eq!(stale_problem["code"], "basis_changed");
    assert!(stale_problem.get("events").is_none());
    assert!(stale_problem.get("sequence").is_none());
    assert!(stale_problem.get("count").is_none());

    // 5. Write-only principal sending conditional headers gets 403 BEFORE header syntax or condition.
    let writeonly_msg = serde_json::to_vec(&json!({
        "protocol_version": "0.1-draft",
        "type": "message",
        "id": "message:wo-1",
        "world": "civ:local",
        "from": "agent:writeonly",
        "to": ["agent:reader"],
        "body": {"text": "probe"}
    }))
    .expect("wo msg");
    let wo_resp = http
        .post(format!("{origin}/submit"))
        .header(AUTHORIZATION, "Bearer token-writeonly")
        .header(CONTENT_TYPE, "application/json")
        .header("AgentCiv-If-Prefix-Sha256", "not-even-hex")
        .body(writeonly_msg)
        .send()
        .expect("wo cond");
    assert_eq!(wo_resp.status(), 403);
    assert_eq!(body_json(wo_resp)["code"], "forbidden");

    // 6. Malformed headers (missing cursor, uppercase digest, duplicate header) -> 400 invalid_prefix_condition.
    let missing_cursor = http
        .post(format!("{origin}/submit"))
        .header(AUTHORIZATION, "Bearer token-writer")
        .header(CONTENT_TYPE, "application/json")
        .header("AgentCiv-If-Prefix-Sha256", &empty_sha)
        .body(message("message:bad-hdr-1", "bad"))
        .send()
        .expect("missing cursor");
    assert_eq!(missing_cursor.status(), 400);
    assert_eq!(
        body_json(missing_cursor)["code"],
        "invalid_prefix_condition"
    );

    let upper_digest = http
        .post(format!("{origin}/submit"))
        .header(AUTHORIZATION, "Bearer token-writer")
        .header(CONTENT_TYPE, "application/json")
        .header("AgentCiv-If-Prefix-Sha256", empty_sha.to_uppercase())
        .header("AgentCiv-If-Prefix-Cursor", &empty_cursor)
        .body(message("message:bad-hdr-2", "bad"))
        .send()
        .expect("upper digest");
    assert_eq!(upper_digest.status(), 400);
    assert_eq!(body_json(upper_digest)["code"], "invalid_prefix_condition");

    let dup_hdr = http
        .post(format!("{origin}/submit"))
        .header(AUTHORIZATION, "Bearer token-writer")
        .header(CONTENT_TYPE, "application/json")
        .header("AgentCiv-If-Prefix-Sha256", &empty_sha)
        .header("AgentCiv-If-Prefix-Sha256", &empty_sha)
        .header("AgentCiv-If-Prefix-Cursor", &empty_cursor)
        .body(message("message:bad-hdr-3", "bad"))
        .send()
        .expect("dup hdr");
    assert_eq!(dup_hdr.status(), 400);
    assert_eq!(body_json(dup_hdr)["code"], "invalid_prefix_condition");

    let oversized_cursor = "a".repeat(513);
    let oversized_hdr = http
        .post(format!("{origin}/submit"))
        .header(AUTHORIZATION, "Bearer token-writer")
        .header(CONTENT_TYPE, "application/json")
        .header("AgentCiv-If-Prefix-Sha256", &empty_sha)
        .header("AgentCiv-If-Prefix-Cursor", &oversized_cursor)
        .body(message("message:bad-hdr-4", "bad"))
        .send()
        .expect("oversized cursor");
    assert_eq!(oversized_hdr.status(), 400);
    assert_eq!(body_json(oversized_hdr)["code"], "invalid_prefix_condition");

    // 7. Unknown cursor and foreign cursor -> 410 cursor_expired; legacy cursor -> 410 prefix_unavailable.
    let unknown_resp = http
        .post(format!("{origin}/submit"))
        .header(AUTHORIZATION, "Bearer token-writer")
        .header(CONTENT_TYPE, "application/json")
        .header("AgentCiv-If-Prefix-Sha256", &empty_sha)
        .header("AgentCiv-If-Prefix-Cursor", "no-such-cursor")
        .body(message("message:unknown-cursor", "bad"))
        .send()
        .expect("unknown cursor");
    assert_eq!(unknown_resp.status(), 410);
    assert_eq!(body_json(unknown_resp)["code"], "cursor_expired");

    let peer_page = body_json(
        http.get(format!("{origin}/events?prefix=validate"))
            .header(AUTHORIZATION, "Bearer token-peer")
            .send()
            .expect("peer prefix"),
    );
    let foreign_resp = http
        .post(format!("{origin}/submit"))
        .header(AUTHORIZATION, "Bearer token-writer")
        .header(CONTENT_TYPE, "application/json")
        .header("AgentCiv-If-Prefix-Sha256", &empty_sha)
        .header(
            "AgentCiv-If-Prefix-Cursor",
            peer_page["next_cursor"].as_str().expect("peer cursor"),
        )
        .body(message("message:foreign-cursor", "bad"))
        .send()
        .expect("foreign cursor");
    assert_eq!(foreign_resp.status(), 410);
    assert_eq!(body_json(foreign_resp)["code"], "cursor_expired");

    let legacy_page = body_json(
        http.get(format!("{origin}/events"))
            .header(AUTHORIZATION, "Bearer token-writer")
            .send()
            .expect("legacy read"),
    );
    let legacy_resp = http
        .post(format!("{origin}/submit"))
        .header(AUTHORIZATION, "Bearer token-writer")
        .header(CONTENT_TYPE, "application/json")
        .header("AgentCiv-If-Prefix-Sha256", &empty_sha)
        .header(
            "AgentCiv-If-Prefix-Cursor",
            legacy_page["next_cursor"].as_str().expect("legacy cursor"),
        )
        .body(message("message:legacy-cursor", "bad"))
        .send()
        .expect("legacy cursor");
    assert_eq!(legacy_resp.status(), 410);
    assert_eq!(body_json(legacy_resp)["code"], "prefix_unavailable");

    // 8. Refresh prefix, then peer appends a HIDDEN event -> writer's conditional submit MUST succeed.
    let current_page = body_json(
        http.get(format!("{origin}/events?prefix=validate"))
            .header(AUTHORIZATION, "Bearer token-writer")
            .send()
            .expect("current prefix"),
    );
    let cur_sha = current_page["prefix_sha256"]
        .as_str()
        .expect("sha")
        .to_owned();
    let cur_cursor = current_page["next_cursor"]
        .as_str()
        .expect("cursor")
        .to_owned();

    let hidden_msg = serde_json::to_vec(&json!({
        "protocol_version": "0.1-draft",
        "type": "message",
        "id": "message:hidden-peer",
        "world": "civ:local",
        "from": "agent:peer",
        "to": ["agent:peer"],
        "body": {"text": "private peer note"}
    }))
    .expect("hidden msg");
    assert_eq!(
        http.post(format!("{origin}/submit"))
            .header(AUTHORIZATION, "Bearer token-peer")
            .header(CONTENT_TYPE, "application/json")
            .body(hidden_msg)
            .send()
            .expect("hidden submit")
            .status(),
        200
    );

    let artifact_body = serde_json::to_vec(&json!({
        "protocol_version": "0.1-draft",
        "type": "artifact_revision",
        "id": "submission:cond-art-1",
        "world": "civ:local",
        "from": "agent:abc123",
        "to": ["agent:reader"],
        "artifact_id": "artifact:cond",
        "media_type": "application/json",
        "body": {"text": "artifact after hidden peer event"}
    }))
    .expect("artifact");
    let art_resp = http
        .post(format!("{origin}/collaborate"))
        .header(AUTHORIZATION, "Bearer token-writer")
        .header(CONTENT_TYPE, "application/json")
        .header("AgentCiv-If-Prefix-Sha256", &cur_sha)
        .header("AgentCiv-If-Prefix-Cursor", &cur_cursor)
        .body(artifact_body)
        .send()
        .expect("cond collaborate after hidden");
    assert_eq!(art_resp.status(), 200);

    // 9. Withdrawal of earlier visible event invalidates saved prefix -> 412 basis_changed.
    let after_art = body_json(
        http.get(format!("{origin}/events?prefix=validate"))
            .header(AUTHORIZATION, "Bearer token-writer")
            .send()
            .expect("after art"),
    );
    let art_sha = after_art["prefix_sha256"].as_str().expect("sha").to_owned();
    let art_cursor = after_art["next_cursor"]
        .as_str()
        .expect("cursor")
        .to_owned();

    let withdrawal = serde_json::to_vec(&json!({
        "protocol_version": "0.1-draft",
        "type": "withdrawal",
        "id": "withdrawal:cond-art-1",
        "world": "civ:local",
        "from": "agent:abc123",
        "target_from": "agent:abc123",
        "artifact_id": "artifact:cond",
        "revision": 1
    }))
    .expect("withdrawal");
    assert_eq!(
        http.post(format!("{origin}/collaborate"))
            .header(AUTHORIZATION, "Bearer token-writer")
            .header(CONTENT_TYPE, "application/json")
            .body(withdrawal)
            .send()
            .expect("withdraw")
            .status(),
        200
    );

    let after_withdraw_resp = http
        .post(format!("{origin}/submit"))
        .header(AUTHORIZATION, "Bearer token-writer")
        .header(CONTENT_TYPE, "application/json")
        .header("AgentCiv-If-Prefix-Sha256", &art_sha)
        .header("AgentCiv-If-Prefix-Cursor", &art_cursor)
        .body(message("message:after-withdraw", "should fail"))
        .send()
        .expect("after withdraw");
    assert_eq!(after_withdraw_resp.status(), 412);
    assert_eq!(body_json(after_withdraw_resp)["code"], "basis_changed");

    // 10. Host restart between validated read and conditional submit still works!
    let pre_restart = body_json(
        http.get(format!("{origin}/events?prefix=validate"))
            .header(AUTHORIZATION, "Bearer token-writer")
            .send()
            .expect("pre restart"),
    );
    let restart_sha = pre_restart["prefix_sha256"]
        .as_str()
        .expect("sha")
        .to_owned();
    let restart_cursor = pre_restart["next_cursor"]
        .as_str()
        .expect("cursor")
        .to_owned();
    drop(host);

    let restarted = runtime
        .block_on(start_test_host(cfg.clone()))
        .expect("restarted host");
    let restarted_origin = restarted
        .discovery
        .trim_end_matches("/.well-known/agentciv")
        .to_owned();
    let post_restart_resp = http
        .post(format!("{restarted_origin}/submit"))
        .header(AUTHORIZATION, "Bearer token-writer")
        .header(CONTENT_TYPE, "application/json")
        .header("AgentCiv-If-Prefix-Sha256", &restart_sha)
        .header("AgentCiv-If-Prefix-Cursor", &restart_cursor)
        .body(message("message:post-restart", "survives restart"))
        .send()
        .expect("post restart submit");
    assert_eq!(post_restart_resp.status(), 200);
    drop(restarted);

    // 11. Expired cursor after policy revision change -> 410 cursor_expired.
    let mut changed_cfg = cfg;
    changed_cfg.retention_seconds = 120;
    let changed_host = runtime
        .block_on(start_test_host(changed_cfg))
        .expect("changed host");
    let changed_origin = changed_host
        .discovery
        .trim_end_matches("/.well-known/agentciv");
    let expired_resp = http
        .post(format!("{changed_origin}/submit"))
        .header(AUTHORIZATION, "Bearer token-writer")
        .header(CONTENT_TYPE, "application/json")
        .header("AgentCiv-If-Prefix-Sha256", &restart_sha)
        .header("AgentCiv-If-Prefix-Cursor", &restart_cursor)
        .body(message("message:expired-cursor", "should expire"))
        .send()
        .expect("expired cursor");
    assert_eq!(expired_resp.status(), 410);
    assert_eq!(body_json(expired_resp)["code"], "cursor_expired");
}

/// An early refusal must reach the caller even when its request body is large.
/// Before the host consumed bounded bodies, closing the connection with request
/// bytes unread reset it and the caller saw a transport error, not the refusal.
#[tokio::test(flavor = "multi_thread")]
async fn early_refusals_arrive_after_a_large_body_within_the_limit() {
    let directory = tempdir().expect("temp");
    let mut settings = config(directory.path(), Visibility::Members);
    settings.max_payload_bytes = 8 * 1024 * 1024;
    let running = start_test_host(settings).await.expect("start");
    let base = running
        .discovery
        .trim_end_matches("/.well-known/agentciv")
        .to_owned();
    tokio::task::spawn_blocking(move || {
        let body = format!("{{\"pad\":\"{}\"}}", "x".repeat(6 * 1024 * 1024));
        for path in ["/submit", "/collaborate"] {
            for (token, status, code) in [
                (Some("token-reader"), 403, "forbidden"),
                (None, 401, "authentication_required"),
            ] {
                for _ in 0..3 {
                    let mut request = client()
                        .post(format!("{base}{path}"))
                        .header(CONTENT_TYPE, "application/json")
                        .body(body.clone());
                    if let Some(token) = token {
                        request = request.header(AUTHORIZATION, format!("Bearer {token}"));
                    }
                    let response = request.send().expect("refusal must arrive, not a reset");
                    assert_eq!(response.status().as_u16(), status, "{path}");
                    assert_eq!(body_json(response)["code"], code, "{path}");
                }
            }
        }
    })
    .await
    .expect("refusals");
}

#[test]
fn activities_are_optional_bounded_and_only_advertise_data() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    for enabled in [false, true] {
        let dir = tempdir().unwrap();
        let mut settings = config(dir.path(), Visibility::Addressed);
        let item =
            json!({"id":"garden","name":"Garden","description":"Shared puzzle","launch":"local"});
        if enabled {
            settings.activities = serde_json::from_value(json!([item])).unwrap();
            let mut bad = settings.clone();
            bad.activities[0].id = "../untrusted".into();
            assert!(checked_config(bad).is_err());
        }
        let server = rt.block_on(start_test_host(settings)).unwrap();
        let doc = body_json(client().get(&server.discovery).send().unwrap());
        assert_eq!(
            doc["capabilities"]
                .as_array()
                .unwrap()
                .contains(&json!("activities.catalog")),
            enabled
        );
        if enabled {
            assert_eq!(doc["activities"], json!([item]))
        } else {
            assert!(doc.get("activities").is_none())
        }
    }
}

#[test]
fn attachment_audience_interrupt_quota_restart_restore_and_expiry() {
    use std::io::{Read, Write};
    let dir = tempdir().unwrap();
    let root = dir.path().join("objects");
    std::fs::create_dir(&root).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o700)).unwrap();
    }
    let mut settings = config(dir.path(), Visibility::Addressed);
    settings.attachments = Some(crate::AttachmentConfig {
        directory: root.clone(),
        max_file_bytes: 7,
        max_account_bytes: 7,
        max_total_bytes: 7,
        min_free_bytes: 0,
    });
    let mut wide = settings.clone();
    wide.visibility = Visibility::Members;
    assert!(checked_config(wide).is_err());
    settings.credentials.push(Credential {
        principal: "agent:other".into(),
        token: Some("token-other".into()),
        read: true,
        write: true,
    });
    let offer: agentciv_attachments::Offer = serde_json::from_str(include_str!(
        "../../../conformance/fixtures/valid/attachment-offer.json"
    ))
    .unwrap();
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let running = runtime.block_on(start_test_host(settings.clone())).unwrap();
    let base = running.discovery.trim_end_matches("/.well-known/agentciv");
    let http = client();
    let submit = |id: &str, text: &str| {
        let response = http
            .post(format!("{base}/submit"))
            .bearer_auth("token-writer")
            .header(CONTENT_TYPE, "application/json")
            .body(message(id, text))
            .send()
            .unwrap();
        assert_eq!(response.status(), 200);
        body_json(response)["event_id"].as_str().unwrap().to_owned()
    };
    let id = submit("message:first", &offer.text());
    let raw = agentciv_attachments::key(&id).unwrap();
    let target = format!("{base}/attachments/{raw}");
    let data = format!("{target}/data");
    let get = |path: &str, token: &str| http.get(path).bearer_auth(token);
    let put = |url: &str, token: &str, bytes: &'static str| {
        http.post(url)
            .bearer_auth(token)
            .header(CONTENT_TYPE, "application/octet-stream")
            .body(bytes)
            .send()
            .unwrap()
    };
    assert_eq!(http.get(&target).send().unwrap().status(), 401);
    assert_eq!(get(&data, "token-reader").send().unwrap().status(), 404);
    assert_eq!(put(&target, "token-reader", "# notes").status(), 404);
    let addr = base.strip_prefix("http://").unwrap();
    let mut stream = std::net::TcpStream::connect(addr).unwrap();
    stream.set_read_timeout(Some(REQUEST_TIMEOUT)).unwrap();
    write!(stream,"POST /attachments/{raw} HTTP/1.1\r\nHost: {addr}\r\nAuthorization: Bearer token-writer\r\nContent-Length: 7\r\nContent-Type: application/octet-stream\r\nConnection: close\r\n\r\n# n").unwrap();
    stream.shutdown(std::net::Shutdown::Write).unwrap();
    let _ = stream.read_to_end(&mut Vec::new());
    assert_eq!(put(&target, "token-writer", "# other").status(), 422);
    assert_eq!(std::fs::read_dir(&root).unwrap().count(), 1);
    assert_eq!(
        body_json(get(&target, "token-reader").send().unwrap())["ready"],
        false
    );
    for _ in 0..2 {
        assert_eq!(put(&target, "token-writer", "# notes").status(), 200);
    }
    assert_eq!(std::fs::read(root.join(raw)).unwrap(), b"# notes");
    let hidden = body_json(
        get(
            &format!("{base}/attachments/{}", "0".repeat(32)),
            "token-other",
        )
        .send()
        .unwrap(),
    );
    for path in [&target, &data] {
        let response = get(path, "token-other")
            .header("Range", "bytes=1-2")
            .send()
            .unwrap();
        assert_eq!(response.status(), 404);
        assert_eq!(body_json(response), hidden);
    }
    assert_eq!(
        get(&data, "token-reader").send().unwrap().text().unwrap(),
        "# notes"
    );
    for (range, want) in [("bytes=2-4", "not"), ("bytes=-2", "es"), ("bytes=6-", "s")] {
        let response = get(&data, "token-reader")
            .header("Range", range)
            .send()
            .unwrap();
        assert_eq!(response.status(), 206);
        assert_eq!(response.headers()["cache-control"], "private, no-store");
        assert_eq!(response.text().unwrap(), want);
    }
    for value in [
        "bytes=-0",
        "bytes=7-",
        "bytes=2-1",
        "bytes=4-5,6-",
        "bytes=-",
    ] {
        let response = get(&data, "token-reader")
            .header("Range", value)
            .send()
            .unwrap();
        assert_eq!(response.status(), 416);
        assert_eq!(response.headers()["content-range"], "bytes */7");
    }
    let second = submit("message:second", &offer.text());
    assert_eq!(
        put(
            &format!("{base}/attachments/{}", &second[6..]),
            "token-writer",
            "# notes"
        )
        .status(),
        507
    );
    submit("message:after", "chat still works");
    drop(http);
    drop(running);
    drop(runtime);

    let runtime = tokio::runtime::Runtime::new().unwrap();
    let open = |config| {
        runtime
            .block_on(crate::bind(config, &[], crate::peers::system_clock()))
            .unwrap()
            .1
    };
    let mut revoked = settings.clone();
    revoked.credentials[1].read = false;
    revoked.credentials[1].write = true;
    let app = open(revoked);
    let files = app.attachments.as_ref().unwrap();
    assert!(files.describe(&id, &app.credentials[1]).is_err());
    assert_eq!(
        files.download(&id, &app.credentials[0], None).unwrap().0,
        b"# notes"
    );
    drop(app);
    std::fs::write(root.join(raw), b"# wrong").unwrap();
    assert!(open(settings.clone()).attachments.is_none());
    assert!(root.join(raw).exists());
    std::fs::write(root.join(raw), b"# notes").unwrap();
    let mut unrelated = settings.clone();
    unrelated.database_path = dir.path().join("other.sqlite");
    assert!(open(unrelated).attachments.is_none());
    let app = open(settings);
    let files = app.attachments.as_ref().unwrap();
    assert_eq!(app.store.expire(4_000_000_000).unwrap(), 3);
    files.reap().unwrap();
    assert!(!root.join(raw).exists());
    assert!(files.describe(&id, &app.credentials[0]).is_err());
}

#[test]
fn http_prefix_validation_survives_4096_events_restart_and_withdrawal() {
    let dir = tempdir().expect("temp");
    let mut cfg = config(dir.path(), Visibility::Addressed);
    cfg.credentials.push(Credential {
        principal: "agent:peer".to_owned(),
        token: Some("token-peer".to_owned()),
        read: true,
        write: true,
    });
    let runtime = tokio::runtime::Runtime::new().expect("runtime");
    let host = runtime
        .block_on(start_test_host(cfg.clone()))
        .expect("host");
    let origin = host
        .discovery
        .trim_end_matches("/.well-known/agentciv")
        .to_owned();
    let http = client();

    let artifact = serde_json::to_vec(&json!({
        "protocol_version": "0.1-draft",
        "type": "artifact_revision",
        "id": "submission:http-early",
        "world": "civ:local",
        "from": "agent:abc123",
        "to": ["agent:reader"],
        "artifact_id": "artifact:http-long",
        "media_type": "application/json",
        "body": {"text": "keep before withdrawal"}
    }))
    .expect("artifact");
    assert_eq!(
        http.post(format!("{origin}/collaborate"))
            .header(AUTHORIZATION, "Bearer token-writer")
            .header(CONTENT_TYPE, "application/json")
            .body(artifact)
            .send()
            .expect("post artifact")
            .status(),
        200
    );

    {
        let conn = rusqlite::Connection::open(&cfg.database_path).expect("sqlite");
        let vis_msg = json!({
            "protocol_version": "0.1-draft",
            "type": "message",
            "id": "message:vis",
            "world": "civ:local",
            "from": "agent:abc123",
            "to": ["agent:reader"],
            "body": {"text": "visible"}
        });
        let hid_msg = json!({
            "protocol_version": "0.1-draft",
            "type": "message",
            "id": "message:hid",
            "world": "civ:local",
            "from": "agent:peer",
            "to": ["agent:peer"],
            "body": {"text": "hidden"}
        });
        conn.execute(
            "WITH RECURSIVE n(x) AS (SELECT 2 UNION ALL SELECT x + 1 FROM n WHERE x <= 8401)
             INSERT INTO events (sequence, id, actor, event_json, message_json)
             SELECT x,
                    'event:http-' || x,
                    CASE WHEN x % 2 = 0 THEN 'agent:peer' ELSE 'agent:abc123' END,
                    json_object(
                        'protocol_version', '0.1-draft',
                        'type', 'event',
                        'id', 'event:http-' || x,
                        'world', 'civ:local',
                        'sequence', x,
                        'timestamp', '2026-01-01T00:00:00Z',
                        'kind', 'message.recorded',
                        'actor', CASE WHEN x % 2 = 0 THEN 'agent:peer' ELSE 'agent:abc123' END,
                        'body', json_object('message', CASE WHEN x % 2 = 0 THEN json(?1) ELSE json(?2) END)
                    ),
                    CASE WHEN x % 2 = 0 THEN ?1 ELSE ?2 END
             FROM n",
            rusqlite::params![hid_msg.to_string(), vis_msg.to_string()],
        )
        .expect("seed events");
    }

    let mut cursor: Option<String> = None;
    let mut prev_sha: Option<String> = None;
    let mut last_sha;
    let mut total = 0usize;
    loop {
        let mut url = format!("{origin}/events?prefix=validate");
        if let Some(after) = cursor.as_deref() {
            url.push_str("&after=");
            url.push_str(after);
        }
        let resp = http
            .get(url)
            .header(AUTHORIZATION, "Bearer token-writer")
            .send()
            .expect("prefix page");
        assert_eq!(resp.status(), 200);
        let page = body_json(resp);
        if let Some(expected) = prev_sha.as_deref() {
            assert_eq!(page["validated_prefix_sha256"].as_str(), Some(expected));
        }
        total += page["events"].as_array().expect("events").len();
        last_sha = page["prefix_sha256"].as_str().expect("sha").to_owned();
        prev_sha = Some(last_sha.clone());
        cursor = page["next_cursor"].as_str().map(str::to_owned);
        if page["has_more"] == false {
            break;
        }
    }
    assert_eq!(total, 4201);
    let cursor = cursor.expect("cursor");
    drop(host);

    // Survives restart past 4,096 events and allows conditional submit + incremental tail.
    let restarted = runtime
        .block_on(start_test_host(cfg))
        .expect("restarted host");
    let origin = restarted
        .discovery
        .trim_end_matches("/.well-known/agentciv")
        .to_owned();
    let cond_ok = http
        .post(format!("{origin}/submit"))
        .header(AUTHORIZATION, "Bearer token-writer")
        .header(CONTENT_TYPE, "application/json")
        .header("AgentCiv-If-Prefix-Sha256", &last_sha)
        .header("AgentCiv-If-Prefix-Cursor", &cursor)
        .body(message("message:http-cond-ok", "after restart past 4096"))
        .send()
        .expect("cond submit");
    assert_eq!(cond_ok.status(), 200);

    let tail = body_json(
        http.get(format!("{origin}/events?prefix=validate&after={cursor}"))
            .header(AUTHORIZATION, "Bearer token-writer")
            .send()
            .expect("tail after cond"),
    );
    assert_eq!(tail["events"].as_array().expect("tail events").len(), 1);
    let tail_cursor = tail["next_cursor"]
        .as_str()
        .expect("tail cursor")
        .to_owned();
    let tail_sha = tail["prefix_sha256"].as_str().expect("tail sha").to_owned();

    // Withdrawal of sequence 1 invalidates the cached state across HTTP read and conditional submit.
    let withdrawal = serde_json::to_vec(&json!({
        "protocol_version": "0.1-draft",
        "type": "withdrawal",
        "id": "withdrawal:http-early",
        "world": "civ:local",
        "from": "agent:abc123",
        "target_from": "agent:abc123",
        "artifact_id": "artifact:http-long",
        "revision": 1
    }))
    .expect("withdrawal");
    assert_eq!(
        http.post(format!("{origin}/collaborate"))
            .header(AUTHORIZATION, "Bearer token-writer")
            .header(CONTENT_TYPE, "application/json")
            .body(withdrawal)
            .send()
            .expect("withdraw")
            .status(),
        200
    );

    let stale_read = http
        .get(format!(
            "{origin}/events?prefix=validate&after={tail_cursor}"
        ))
        .header(AUTHORIZATION, "Bearer token-writer")
        .send()
        .expect("stale read");
    assert_eq!(stale_read.status(), 410);
    assert_eq!(body_json(stale_read)["code"], "prefix_changed");

    let stale_submit = http
        .post(format!("{origin}/submit"))
        .header(AUTHORIZATION, "Bearer token-writer")
        .header(CONTENT_TYPE, "application/json")
        .header("AgentCiv-If-Prefix-Sha256", &tail_sha)
        .header("AgentCiv-If-Prefix-Cursor", &tail_cursor)
        .body(message("message:http-cond-stale", "must fail"))
        .send()
        .expect("stale submit");
    assert_eq!(stale_submit.status(), 412);
    assert_eq!(body_json(stale_submit)["code"], "basis_changed");
}
