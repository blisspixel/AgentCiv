use super::*;
#[test]
fn date_boundaries_follow_live_routing_and_cursor_ownership_after_restart() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("history.sqlite");
    let open = |mode| Store::open(&path, "civ:test", mode, 60, &[]).unwrap();
    let store = open(Visibility::Addressed);
    let req = |direction: &str, after: Option<String>| Browse {
        direction: direction.to_owned(),
        after,
        from: Some("2024-02-29".into()),
        through: Some("2024-02-29".into()),
    };
    {
        let conn = store.conn.lock().unwrap();
        for seq in 1..=90 {
            let stamp = match seq {
                1 => "2020-01-01T00:00:00Z",
                2 => "2024-02-29T00:00:00Z",
                90 => "2026-01-01T00:00:00Z",
                _ => "2024-02-29T23:59:59Z",
            };
            let event = json!({"sequence":seq,"timestamp":stamp,"body":{"text":"sample"}});
            let dst = if seq % 2 == 0 { "reader" } else { "other" };
            conn.execute("INSERT INTO events(sequence,id,actor,event_json,message_json) VALUES(?1,?2,'author',?3,?4)",
                params![seq,format!("record{seq}"),event.to_string(),json!({"to":["author",dst]}).to_string()]).unwrap();
        }
    }
    let first = store
        .browse("reader", "civ:test", true, req("oldest", None))
        .unwrap();
    assert_eq!(first["events"][0]["sequence"], 2);
    assert_eq!(first["events"][31]["sequence"], 64);
    let token = first["later"].as_str().unwrap().to_owned();
    let next = || req("later", Some(token.clone()));
    assert!(matches!(
        store.browse("other", "civ:test", true, next()),
        Err(ReadError::ForeignCursor)
    ));
    assert!(matches!(
        store.browse("reader", "civ:test", false, next()),
        Err(ReadError::Forbidden)
    ));
    assert!(matches!(
        store.read_page("reader", "civ:test", Some(&token), true),
        Err(ReadError::InvalidCursor)
    ));
    let mut bad = next();
    bad.through = Some("2024-03-01".into());
    assert!(matches!(
        store.browse("reader", "civ:test", true, bad),
        Err(ReadError::InvalidCursor)
    ));
    for date in ["2025-02-29", "1", "2024-01-01"] {
        let mut bad = req("newest", None);
        bad.through = Some(date.to_owned());
        assert!(matches!(
            store.browse("reader", "civ:test", true, bad),
            Err(ReadError::InvalidCursor)
        ))
    }
    drop(store);
    let store = open(Visibility::Addressed);
    let last = store.browse("reader", "civ:test", true, next()).unwrap();
    assert_eq!(last["events"].as_array().unwrap().len(), 12);
    assert_eq!(last["events"][11]["sequence"], 88);
    assert!(last["later"].is_null());
    assert!(store.redact_event(88).unwrap());
    let recent = store
        .browse("reader", "civ:test", true, req("newest", None))
        .unwrap();
    assert_eq!(recent["events"][0]["kind"], "event.redacted");
    assert_eq!(recent["events"][0]["body"], json!({}));
    drop(store);
    let restricted = open(Visibility::SenderOnly);
    assert!(matches!(
        restricted.browse("reader", "civ:test", true, next()),
        Err(ReadError::Expired)
    ));
    let fresh = restricted
        .browse("reader", "civ:test", true, req("newest", None))
        .unwrap();
    assert_eq!(fresh["events"], json!([]));
    drop(restricted);
    let members = open(Visibility::Members);
    let all = members
        .browse("reader", "civ:test", true, req("newest", None))
        .unwrap();
    assert_eq!(all["events"][0]["sequence"], 89);
    members
        .conn
        .lock()
        .unwrap()
        .execute("DELETE FROM events WHERE sequence=89", [])
        .unwrap();
    let remaining = members
        .browse("reader", "civ:test", true, req("newest", None))
        .unwrap();
    assert_eq!(remaining["events"][0]["sequence"], 88);
}
