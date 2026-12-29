use super::*;
use crate::store::{
    ReadError,
    pages::{EventPages, Request},
    search::Search,
};
use crate::tests::{body_json, client, config};
use serde_json::json;
use tempfile::tempdir;

#[test]
fn configurable_limits_and_scoped_retry_after() {
    let dir = tempdir().unwrap();
    let mut cfg = config(dir.path(), Visibility::Addressed);
    cfg.resources = serde_json::from_value(json!({"connection_slots":512,"requests_per_minute":1,
        "max_cursor_principals":10000,"max_cursors_per_principal":2,"search":true}))
    .unwrap();
    assert_eq!(cfg.resources.connections().slots, 512);
    assert_eq!(cfg.resources.connections().idle.as_secs(), 120);
    for invalid in [
        json!({"idle_seconds":1}),
        json!({"connection_slots":0}),
        json!({"max_cursor_principals":100001}),
        json!({"max_cursors_per_principal":0}),
        json!({"requests_per_minute":0}),
    ] {
        let mut bad = cfg.clone();
        bad.resources = serde_json::from_value(invalid).unwrap();
        assert!(checked_config(bad).is_err());
    }
    assert!(serde_json::from_value::<Resources>(json!({"unknown":1})).is_err());
    let now = std::time::Instant::now();
    let gate = resources::Admission::new(cfg.resources, &cfg.credentials);
    assert_eq!(gate.admit("agent:reader", now), Ok(()));
    assert_eq!(
        gate.admit("agent:reader", now + std::time::Duration::from_secs(59)),
        Err(1)
    );
    assert_eq!(
        gate.admit("agent:reader", now + std::time::Duration::from_secs(60)),
        Ok(())
    );
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let running = runtime.block_on(start_test_host(cfg)).unwrap();
    let base = running.discovery.trim_end_matches("/.well-known/agentciv");
    let http = client();
    let doc = body_json(http.get(&running.discovery).send().unwrap());
    assert_eq!(doc["limits"]["max_cursor_principals"], 10000);
    assert_eq!(doc["limits"]["max_cursors_per_principal"], 2);
    assert!(
        doc["capabilities"]
            .as_array()
            .unwrap()
            .contains(&json!("events.search"))
    );
    let page = |token| {
        http.get(format!("{base}/events"))
            .bearer_auth(token)
            .send()
            .unwrap()
    };
    assert_eq!(page("unknown").status(), 401);
    assert_eq!(page("token-reader").status(), 200);
    let limited = page("token-reader");
    assert_eq!(limited.status(), 429);
    assert!(
        (1..=60).contains(
            &limited.headers()["retry-after"]
                .to_str()
                .unwrap()
                .parse::<i32>()
                .unwrap()
        )
    );
    assert_eq!(body_json(limited)["code"], "rate_limited");
    assert_eq!(page("token-writer").status(), 200);
}

#[test]
fn a_one_position_window_survives_restart_without_recycling_prior_slots() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("board.sqlite");
    let grants: Vec<_> = (0..500)
        .map(|i| (format!("agent:p{i}"), true, true))
        .collect();
    let resources = Resources {
        max_cursor_principals: 500,
        max_cursors_per_principal: 1,
        ..Default::default()
    };
    let open = || {
        Store::open_with_expiry(
            &path,
            "civ:test",
            Visibility::Addressed,
            60,
            &grants,
            None,
            resources,
        )
    };
    let store = open().unwrap();
    let read = |store: &Store| store.read_page("agent:p499", "civ:test", None, true);
    let page = read(&store).unwrap();
    let post=json!({"type":"message","protocol_version":"0.1-draft","id":"message:one","world":"civ:test",
        "from":"agent:p0","to":["agent:p499"],"body":{"text":"a"}}).to_string();
    store
        .submit("agent:p0", "civ:test", post.as_bytes())
        .unwrap();
    // The new boundary retires the only earlier position instead of refusing the reader.
    let later = read(&store).unwrap();
    assert_ne!(later["next_cursor"], page["next_cursor"]);
    drop(store);
    assert!(matches!(
        Store::open(&path, "civ:test", Visibility::Members, 42, &[]),
        Err(StoreError::CursorOwnersFull)
    ));
    let reopened = open().unwrap();
    assert!(matches!(
        reopened.read_page("agent:p499", "civ:test", page["next_cursor"].as_str(), true),
        Err(ReadError::Expired)
    ));
    assert!(
        reopened
            .read_page(
                "agent:p499",
                "civ:test",
                later["next_cursor"].as_str(),
                true
            )
            .is_ok()
    );
    assert!(
        reopened
            .read_page("agent:p0", "civ:test", None, true)
            .is_ok()
    );
}

#[test]
fn search_bounds_nonmatches_and_binds_room_query_reader_and_expiry() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("board.sqlite");
    let grants = vec![
        ("agent:writer".into(), true, true),
        ("agent:reader".into(), true, false),
    ];
    let store = Store::open(&path, "civ:test", Visibility::Addressed, 60, &grants).unwrap();
    let post = |store: &Store, n: usize, who: &str, topic: &str, text: &str| {
        let record=json!({"type":"message","protocol_version":"0.1-draft","id":format!("message:item{n}"),"world":"civ:test",
            "from":"agent:writer","to":[who],"body":{"text":text,"topic":topic}}).to_string();
        store
            .submit("agent:writer", "civ:test", record.as_bytes())
            .unwrap();
    };
    post(&store, 0, "agent:reader", "Birds", "BLUE HERON");
    drop(store);
    let store = Store::open_with_expiry(
        &path,
        "civ:test",
        Visibility::Addressed,
        60,
        &grants,
        None,
        Resources {
            search: true,
            ..Default::default()
        },
    )
    .unwrap();
    for i in 1..=128 {
        post(&store, i, "agent:reader", "Birds", "plain");
    }
    post(&store, 129, "agent:reader", "Flowers", "blue iris");
    post(&store, 130, "agent:writer", "Birds", "hidden blue");
    let search = |who: &str, text: &str, topic: Option<&str>, after: Option<&str>| {
        store.page(
            who,
            "civ:test",
            true,
            Request::Search(Search {
                text: text.into(),
                room: topic.map(str::to_owned),
                after: after.map(str::to_owned),
            }),
        )
    };
    let first = search("agent:reader", "blue", Some("Birds"), None).unwrap();
    assert_eq!(first["events"], json!([]));
    let token = Some(first["next"].as_str().unwrap());
    let second = search("agent:reader", "blue", Some("Birds"), token).unwrap();
    assert_eq!(second["events"][0]["sequence"], 1);
    assert!(second["next"].is_null());
    let both = search("agent:reader", "blue", None, None).unwrap();
    assert_eq!(both["events"][0]["sequence"], 130);
    assert!(!both.to_string().contains("hidden blue"));
    assert!(matches!(
        search("agent:writer", "blue", Some("Birds"), token),
        Err(ReadError::ForeignCursor)
    ));
    assert!(matches!(
        search("agent:reader", "red", Some("Birds"), token),
        Err(ReadError::InvalidCursor)
    ));
    assert!(matches!(
        search("agent:reader", "blue", None, token),
        Err(ReadError::InvalidCursor)
    ));
    let many = search("agent:reader", "plain", Some("Birds"), None).unwrap();
    assert_eq!(many["events"].as_array().unwrap().len(), 32);
    assert!(many["next"].is_string());
    store.expire(4_000_000_000).unwrap();
    assert!(matches!(
        search("agent:reader", "blue", Some("Birds"), token),
        Err(ReadError::Expired)
    ));
    assert_eq!(
        search("agent:reader", "blue", None, None).unwrap()["events"],
        json!([])
    );
}

#[test]
fn search_is_opt_in_and_requires_read_permission_before_parsing() {
    for enabled in [false, true] {
        let dir = tempdir().unwrap();
        let mut cfg = config(dir.path(), Visibility::Members);
        cfg.credentials[0].read = false;
        cfg.resources.search = enabled;
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let running = runtime.block_on(start_test_host(cfg)).unwrap();
        let base = running.discovery.trim_end_matches("/.well-known/agentciv");
        let http = client();
        let send = |token, text: &str| {
            http.post(format!("{base}/events/search"))
                .bearer_auth(token)
                .header("Content-Type", "application/json")
                .body(text.to_owned())
                .send()
                .unwrap()
        };
        assert_eq!(
            send("token-reader", r#"{"text":"blue"}"#).status(),
            if enabled { 200 } else { 404 }
        );
        if enabled {
            assert_eq!(send("token-writer", "bad").status(), 403);
            assert_eq!(send("other", "bad").status(), 401);
            for q in [
                json!({"text":" "}),
                json!({"text":"x".repeat(257)}),
                json!({"text":"a","room":"\n"}),
                json!({"text":"ok","actor":"any"}),
            ] {
                assert_eq!(send("token-reader", &q.to_string()).status(), 400);
            }
            assert_eq!(
                send("token-reader", r#"{"text":"x","text":"y"}"#).status(),
                400
            );
        }
    }
}
