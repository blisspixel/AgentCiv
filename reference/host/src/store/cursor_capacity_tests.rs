use super::*;

/// Fill `principal`'s window with retirable rows whose recency is older than anything minted.
fn fill_window(connection: &Connection, principal: &str, rows: i64) {
    connection
        .execute(
            "WITH RECURSIVE n(x) AS (SELECT 1 UNION ALL SELECT x+1 FROM n WHERE x < ?1)
        INSERT INTO cursors(token, principal, last_sequence, revision, used)
        SELECT 'existing-' || x, ?2, x, 1, x - ?1 - 1 FROM n",
            params![rows, principal],
        )
        .unwrap();
}

fn retirable(connection: &Connection, principal: &str) -> i64 {
    connection
        .query_row(
            "SELECT COUNT(*) FROM cursors WHERE principal = ?1 AND used IS NOT NULL",
            [principal],
            |row| row.get(0),
        )
        .unwrap()
}

fn has_row(connection: &Connection, token: &str) -> bool {
    connection
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM cursors WHERE token = ?1)",
            [token],
            |row| row.get(0),
        )
        .unwrap()
}

#[test]
fn concurrent_admission_cannot_overbook_the_window() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("world.sqlite");
    let store = Store::open(&path, "civ:quota", Visibility::Members, 60, &[]).unwrap();
    let connection = store.conn.lock().unwrap();
    admit_cursor_owner(&connection, "agent:one").unwrap();
    fill_window(&connection, "agent:one", MAX_CURSORS_PER_OWNER - 1);
    drop(connection);
    let outcomes = std::thread::scope(|scope| {
        let workers: Vec<_> = (0..4)
            .map(|index| {
                let path = &path;
                scope.spawn(move || {
                    let connection = Connection::open(path).unwrap();
                    connection.busy_timeout(Duration::from_secs(5)).unwrap();
                    connection.execute_batch("BEGIN IMMEDIATE").unwrap();
                    let outcome = cursor_at(&connection, "agent:one", 1, 10000 + index);
                    connection.execute_batch("COMMIT").unwrap();
                    outcome
                })
            })
            .collect();
        workers
            .into_iter()
            .map(|worker| worker.join().unwrap())
            .collect::<Vec<_>>()
    });
    // Every reader gets a position; the window never holds more than its bound.
    assert!(outcomes.iter().all(Result::is_ok));
    let connection = store.conn.lock().unwrap();
    assert_eq!(retirable(&connection, "agent:one"), MAX_CURSORS_PER_OWNER);
    for oldest in ["existing-1", "existing-2", "existing-3"] {
        assert!(!has_row(&connection, oldest));
    }
    assert!(has_row(&connection, "existing-4"));
}

#[test]
fn ten_thousand_distinct_boundaries_and_generations_never_lock_out() {
    for changing_policy in [false, true] {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("world.sqlite");
        let store = Store::open(&path, "civ:quota", Visibility::Members, 60, &[]).unwrap();
        let connection = store.conn.lock().unwrap();
        connection.execute_batch("BEGIN IMMEDIATE").unwrap();
        let mut issued = Vec::with_capacity(10_000);
        for index in 0..10_000 {
            let (revision, boundary) = if changing_policy {
                (index + 1, 0)
            } else {
                (1, index)
            };
            issued.push(cursor_at(&connection, "agent:one", revision, boundary).unwrap());
        }
        connection
            .execute_batch("COMMIT; PRAGMA wal_checkpoint(TRUNCATE)")
            .unwrap();
        let count: i64 = connection
            .query_row("SELECT COUNT(*) FROM cursors", [], |row| row.get(0))
            .unwrap();
        assert_eq!(count, MAX_CURSORS_PER_OWNER);
        assert!(std::fs::metadata(&path).unwrap().len() < 2 * 1024 * 1024);
        let unique: std::collections::BTreeSet<_> = issued.iter().collect();
        assert_eq!(unique.len(), 10_000);
        // The newest window is live; every older position retired but is still recognized.
        let window = usize::try_from(MAX_CURSORS_PER_OWNER).unwrap();
        assert!(
            issued[10_000 - window..]
                .iter()
                .all(|t| has_row(&connection, t))
        );
        let first = &issued[0];
        assert!(!has_row(&connection, first));
        assert_eq!(first.len(), cursors::TOKEN_HEX);
        let answer = |principal, feed, token: &str| {
            cursors::missing(&connection, principal, feed, token).unwrap()
        };
        assert!(matches!(
            answer("agent:one", None, first),
            ReadError::Expired
        ));
        assert!(matches!(
            answer("agent:two", None, first),
            ReadError::ForeignCursor
        ));
        assert!(matches!(
            answer("agent:one", Some("changes"), first),
            ReadError::InvalidCursor
        ));
        let mut tampered = first.clone();
        tampered.replace_range(0..1, if first.starts_with('0') { "1" } else { "0" });
        assert!(matches!(
            answer("agent:one", None, &tampered),
            ReadError::InvalidCursor
        ));
        assert!(matches!(
            answer("agent:one", None, &first.to_uppercase()),
            ReadError::InvalidCursor
        ));
        // Another owner keeps its own window, and the newest boundary is reused.
        assert!(cursor_at(&connection, "agent:two", 1, 1).is_ok());
        let (revision, boundary) = if changing_policy {
            (10_000, 0)
        } else {
            (1, 9_999)
        };
        assert_eq!(
            &cursor_at(&connection, "agent:one", revision, boundary).unwrap(),
            issued.last().unwrap()
        );
    }
}

#[test]
fn owner_reservations_are_finite_durable_and_do_not_recycle_on_policy_change() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("world.sqlite");
    let grants: Vec<_> = (0..MAX_CURSOR_OWNERS)
        .map(|index| (format!("agent:{index}"), true, true))
        .collect();
    let store = Store::open(&path, "civ:quota", Visibility::Members, 60, &grants).unwrap();
    drop(store);
    assert!(Store::open(&path, "civ:quota", Visibility::SenderOnly, 60, &grants).is_ok());
    assert!(matches!(
        Store::open(
            &path,
            "civ:quota",
            Visibility::Members,
            60,
            &[("agent:new".to_owned(), true, true)]
        ),
        Err(StoreError::CursorOwnersFull)
    ));
    let connection = Connection::open(&path).unwrap();
    let count: i64 = connection
        .query_row("SELECT COUNT(*) FROM cursor_owners", [], |row| row.get(0))
        .unwrap();
    assert_eq!(count, MAX_CURSOR_OWNERS);
    assert!(matches!(
        admit_cursor_owner(&connection, &"x".repeat(1025)),
        Err(ReadError::Capacity)
    ));
    assert!(Store::open(&path, "civ:quota", Visibility::SenderOnly, 60, &grants).is_ok());
}

#[test]
fn legacy_over_quota_tokens_are_preserved_and_new_positions_are_still_admitted() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("world.sqlite");
    let store = Store::open(&path, "civ:quota", Visibility::Members, 60, &[]).unwrap();
    let connection = store.conn.lock().unwrap();
    connection
        .execute(
            "WITH RECURSIVE n(x) AS (SELECT 0 UNION ALL SELECT x+1 FROM n WHERE x < ?1)
        INSERT INTO cursors(token, principal, last_sequence, revision) SELECT 'legacy-' || x,'agent:legacy',x,1 FROM n",
            params![MAX_CURSORS_PER_OWNER],
        )
        .unwrap();
    drop(connection);
    drop(store);
    let reopened = Store::open(&path, "civ:quota", Visibility::Members, 60, &[]).unwrap();
    let connection = reopened.conn.lock().unwrap();
    connection.execute_batch("BEGIN IMMEDIATE").unwrap();
    assert_eq!(
        cursor_at(&connection, "agent:legacy", 1, 0).unwrap(),
        "legacy-0"
    );
    // Twice the window of new boundaries: none refused, none of the legacy rows retired.
    for boundary in 0..2 * MAX_CURSORS_PER_OWNER {
        cursor_at(&connection, "agent:legacy", 2, boundary).unwrap();
    }
    connection.execute_batch("COMMIT").unwrap();
    let legacy: i64 = connection
        .query_row(
            "SELECT COUNT(*) FROM cursors WHERE used IS NULL",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(legacy, MAX_CURSORS_PER_OWNER + 1);
    assert_eq!(
        retirable(&connection, "agent:legacy"),
        MAX_CURSORS_PER_OWNER
    );
    // An unknown legacy-shaped token is still unknown rather than expired.
    assert!(matches!(
        cursors::missing(&connection, "agent:legacy", None, "legacy-unknown").unwrap(),
        ReadError::InvalidCursor
    ));
}

#[test]
fn a_reused_or_resumed_position_is_not_the_next_one_retired() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("world.sqlite");
    let resources = crate::Resources {
        max_cursors_per_principal: 3,
        ..Default::default()
    };
    let store = Store::open_with_expiry(
        &path,
        "civ:quota",
        Visibility::Members,
        60,
        &[],
        None,
        resources,
    )
    .unwrap();
    let connection = store.conn.lock().unwrap();
    let a = cursor_at(&connection, "agent:one", 1, 1).unwrap();
    let b = cursor_at(&connection, "agent:one", 1, 2).unwrap();
    let c = cursor_at(&connection, "agent:one", 1, 3).unwrap();
    // Reusing `a` makes it the most recent, so the next boundary retires `b`.
    assert_eq!(cursor_at(&connection, "agent:one", 1, 1).unwrap(), a);
    let d = cursor_at(&connection, "agent:one", 1, 4).unwrap();
    assert!(has_row(&connection, &a) && !has_row(&connection, &b));
    assert!(has_row(&connection, &c) && has_row(&connection, &d));
    // Touching the newest row writes nothing; touching an older one promotes it.
    let before: i64 = connection
        .query_row("SELECT used FROM cursors WHERE token = ?1", [&d], |r| {
            r.get(0)
        })
        .unwrap();
    cursors::touch(&connection, "agent:one", &d).unwrap();
    let after: i64 = connection
        .query_row("SELECT used FROM cursors WHERE token = ?1", [&d], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(before, after);
    cursors::touch(&connection, "agent:one", &c).unwrap();
    cursor_at(&connection, "agent:one", 1, 5).unwrap();
    assert!(!has_row(&connection, &a) && has_row(&connection, &c));
    assert_eq!(retirable(&connection, "agent:one"), 3);
}

fn insert_event(connection: &Connection, sequence: i64) {
    let message = json!({"protocol_version":"0.1-draft","type":"message","world":"civ:long",
        "id":format!("message:item-{sequence}"),"from":"agent:writer","to":["agent:reader"],
        "body":{"text":format!("item {sequence}")}});
    let event = json!({"protocol_version":"0.1-draft","type":"event","world":"civ:long",
        "id":format!("event:item-{sequence}"),"sequence":sequence,"timestamp":"2026-01-01T00:00:00Z",
        "actor":"agent:writer","kind":"message.recorded","body":{"message":message}});
    connection
        .execute(
            "INSERT INTO events(sequence, id, actor, event_json, message_json) VALUES(?1, ?2, 'agent:writer', ?3, ?4)",
            params![sequence, format!("event:item-{sequence}"), event.to_string(), message.to_string()],
        )
        .unwrap();
}

#[test]
fn a_reader_crosses_ten_thousand_sequential_boundaries_without_lockout() {
    const WINDOW: i64 = 16;
    const BOUNDARIES: i64 = 10_001;
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("world.sqlite");
    let grants = [
        ("agent:writer".to_owned(), true, true),
        ("agent:reader".to_owned(), true, false),
    ];
    let resources = crate::Resources {
        max_cursors_per_principal: WINDOW,
        ..Default::default()
    };
    let store = Store::open_with_expiry(
        &path,
        "civ:long",
        Visibility::Members,
        86_400,
        &grants,
        None,
        resources,
    )
    .unwrap();
    // Test speed only: the durability setting is checked at open and is not under test here.
    store
        .conn
        .lock()
        .unwrap()
        .execute_batch("PRAGMA synchronous=OFF")
        .unwrap();
    let read =
        |after: Option<&str>| store.read_prefix_page("agent:reader", "civ:long", after, true);
    let mut cursor = read(None).unwrap()["next_cursor"]
        .as_str()
        .unwrap()
        .to_owned();
    let first = cursor.clone();
    for sequence in 1..=BOUNDARIES {
        insert_event(&store.conn.lock().unwrap(), sequence);
        let page = read(Some(&cursor)).unwrap();
        assert_eq!(page["events"].as_array().unwrap().len(), 1);
        let next = page["next_cursor"].as_str().unwrap().to_owned();
        assert_ne!(next, cursor);
        cursor = next;
    }
    {
        let connection = store.conn.lock().unwrap();
        assert_eq!(retirable(&connection, "agent:reader"), WINDOW);
        let total: i64 = connection
            .query_row("SELECT COUNT(*) FROM cursors", [], |row| row.get(0))
            .unwrap();
        assert_eq!(total, WINDOW);
    }
    // The newest position still polls without new rows; a retired one reports expiry.
    let poll = read(Some(&cursor)).unwrap();
    assert_eq!(poll["next_cursor"].as_str(), Some(cursor.as_str()));
    assert!(matches!(read(Some(&first)), Err(ReadError::Expired)));
    assert!(matches!(
        store.read_prefix_page("agent:writer", "civ:long", Some(&first), true),
        Err(ReadError::ForeignCursor)
    ));
    assert!(matches!(
        store.read_changes("agent:reader", "civ:long", Some(&first), true),
        Err(ReadError::InvalidCursor)
    ));
    // Withdrawing an early original still invalidates the saved prefix of the newest position.
    assert!(store.redact_event(1).unwrap());
    assert!(matches!(read(Some(&cursor)), Err(ReadError::PrefixChanged)));
    assert!(
        store
            .read_page("agent:reader", "civ:long", Some(&cursor), true)
            .is_ok()
    );
    // Restart keeps the window and the host key, so retired tokens keep their answer.
    drop(store);
    let reopened = Store::open_with_expiry(
        &path,
        "civ:long",
        Visibility::Members,
        86_400,
        &grants,
        None,
        resources,
    )
    .unwrap();
    assert!(matches!(
        reopened.read_page("agent:reader", "civ:long", Some(&first), true),
        Err(ReadError::Expired)
    ));
    assert!(
        reopened
            .read_page("agent:reader", "civ:long", Some(&cursor), true)
            .is_ok()
    );
}
