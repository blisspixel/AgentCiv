use super::*;

fn message(author: &str, id: &str) -> Vec<u8> {
    json!({"protocol_version":"0.1-draft","type":"message","world":"civ:prefix","from":author,"id":id,"to":[author],"body":{"text":"Exact source"}}).to_string().into_bytes()
}

#[test]
fn prefix_checks_legacy_access_hidden_changes_and_replaced_originals() {
    let directory = tempfile::tempdir().unwrap();
    let store = Store::open(
        &directory.path().join("world.sqlite"),
        "civ:prefix",
        Visibility::SenderOnly,
        60,
        &[
            ("agent:a".into(), true, true),
            ("agent:b".into(), true, true),
        ],
    )
    .unwrap();
    let base = store
        .read_page("agent:a", "civ:prefix", None, true)
        .unwrap();
    assert!(matches!(
        store.read_prefix_page("agent:a", "civ:prefix", base["next_cursor"].as_str(), true),
        Err(ReadError::PrefixUnavailable)
    ));
    let first = store
        .read_prefix_page("agent:a", "civ:prefix", None, true)
        .unwrap();
    let cursor = first["next_cursor"].as_str();
    assert!(matches!(
        store.read_prefix_page("agent:b", "civ:prefix", cursor, true),
        Err(ReadError::ForeignCursor)
    ));
    assert!(matches!(
        store.read_prefix_page("agent:a", "civ:prefix", Some("unknown"), false),
        Err(ReadError::Forbidden)
    ));
    assert!(matches!(
        store.read_prefix_page("agent:a", "civ:prefix", Some("unknown"), true),
        Err(ReadError::InvalidCursor)
    ));
    store
        .submit(
            "agent:b",
            "civ:prefix",
            &message("agent:b", "message:hidden"),
        )
        .unwrap();
    assert_eq!(
        first,
        store
            .read_prefix_page("agent:a", "civ:prefix", cursor, true)
            .unwrap()
    );
    store
        .submit(
            "agent:a",
            "civ:prefix",
            &message("agent:a", "message:visible"),
        )
        .unwrap();
    let next = store
        .read_prefix_page("agent:a", "civ:prefix", cursor, true)
        .unwrap();
    assert_eq!(next["validated_prefix_sha256"], first["prefix_sha256"]);
    assert_eq!(next["events"].as_array().unwrap().len(), 1);
    assert_ne!(next["prefix_sha256"], first["prefix_sha256"]);
    let connection = store.conn.lock().unwrap();
    connection.execute("UPDATE events SET event_json=json_set(event_json, '$.kind', 'event.redacted', '$.body', json('{}')) WHERE actor='agent:b'", []).unwrap();
    drop(connection);
    assert!(
        store
            .read_prefix_page("agent:a", "civ:prefix", next["next_cursor"].as_str(), true)
            .is_ok()
    );
    let connection = store.conn.lock().unwrap();
    connection.execute("UPDATE events SET event_json=json_set(event_json, '$.kind', 'event.redacted', '$.body', json('{}')) WHERE actor='agent:a'", []).unwrap();
    drop(connection);
    assert!(matches!(
        store.read_prefix_page("agent:a", "civ:prefix", next["next_cursor"].as_str(), true),
        Err(ReadError::PrefixChanged)
    ));
}

#[test]
fn cursor_generation_changes_only_when_this_callers_read_policy_changes() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("world.sqlite");
    let grants = [("agent:a".into(), true, true)];
    let store = Store::open(&path, "civ:prefix", Visibility::Members, 60, &grants).unwrap();
    let first = store
        .read_prefix_page("agent:a", "civ:prefix", None, true)
        .unwrap();
    drop(store);
    let added = [
        ("agent:a".into(), true, false),
        ("agent:b".into(), true, true),
    ];
    let store = Store::open(&path, "civ:prefix", Visibility::Members, 60, &added).unwrap();
    assert_eq!(
        first,
        store
            .read_prefix_page("agent:a", "civ:prefix", first["next_cursor"].as_str(), true)
            .unwrap()
    );
    drop(store);
    let revoked = [
        ("agent:a".into(), false, true),
        ("agent:b".into(), true, true),
    ];
    let store = Store::open(&path, "civ:prefix", Visibility::Members, 60, &revoked).unwrap();
    assert!(matches!(
        store.read_prefix_page(
            "agent:a",
            "civ:prefix",
            first["next_cursor"].as_str(),
            false
        ),
        Err(ReadError::Forbidden)
    ));
    drop(store);
    let store = Store::open(&path, "civ:prefix", Visibility::Members, 60, &grants).unwrap();
    assert!(matches!(
        store.read_prefix_page("agent:a", "civ:prefix", first["next_cursor"].as_str(), true),
        Err(ReadError::Expired)
    ));
}

#[test]
fn prefix_scales_past_4096_events_and_16_mib_with_exact_digest_parity() {
    let directory = tempfile::tempdir().unwrap();
    let store = Store::open(
        &directory.path().join("world.sqlite"),
        "civ:prefix",
        Visibility::Members,
        60,
        &[("agent:a".into(), true, true)],
    )
    .unwrap();
    store
        .submit(
            "agent:a",
            "civ:prefix",
            &message("agent:a", "message:template"),
        )
        .unwrap();
    {
        let connection = store.conn.lock().unwrap();
        connection
            .execute(
                "WITH RECURSIVE n(x) AS (SELECT 2 UNION ALL SELECT x+1 FROM n WHERE x < 4500)
                 INSERT INTO events (sequence, id, actor, event_json, message_json)
                 SELECT x, 'event:extra-' || x, actor,
                        json_set(event_json, '$.sequence', x, '$.id', 'event:extra-' || x),
                        message_json
                 FROM n, events WHERE sequence = 1",
                [],
            )
            .unwrap();
    }

    let mut cursor: Option<String> = None;
    let mut total_events = 0usize;
    let mut last_sha;
    let mut prev_sha: Option<String> = None;
    loop {
        let page = store
            .read_prefix_page("agent:a", "civ:prefix", cursor.as_deref(), true)
            .unwrap();
        if let Some(expected) = prev_sha.as_deref() {
            assert_eq!(page["validated_prefix_sha256"].as_str(), Some(expected));
        }
        let batch = page["events"].as_array().unwrap().len();
        total_events += batch;
        last_sha = page["prefix_sha256"].as_str().unwrap().to_owned();
        prev_sha = Some(last_sha.clone());
        cursor = page["next_cursor"].as_str().map(str::to_owned);
        if page["has_more"] == false {
            break;
        }
    }
    assert_eq!(total_events, 4500);
    let expected_full = {
        let connection = store.conn.lock().unwrap();
        prefix_digest(&connection, "agent:a", Visibility::Members, 4500).unwrap()
    };
    assert_eq!(last_sha, expected_full);

    // A large (> 16 MiB) event payload also succeeds without hitting a prefix byte cliff.
    let large = "x".repeat(16 * 1024 * 1024 + 64);
    {
        let connection = store.conn.lock().unwrap();
        connection
            .execute(
                "INSERT INTO events (sequence, id, actor, event_json, message_json)
                 SELECT 4501, 'event:large-4501', actor,
                        json_set(event_json, '$.sequence', 4501, '$.id', 'event:large-4501', '$.extension', ?1),
                        message_json
                 FROM events WHERE sequence = 1",
                params![large],
            )
            .unwrap();
    }
    let tail = store
        .read_prefix_page("agent:a", "civ:prefix", cursor.as_deref(), true)
        .unwrap();
    assert_eq!(
        tail["validated_prefix_sha256"].as_str(),
        Some(last_sha.as_str())
    );
    assert_eq!(tail["events"].as_array().unwrap().len(), 1);
    let expected_large = {
        let connection = store.conn.lock().unwrap();
        prefix_digest(&connection, "agent:a", Visibility::Members, 4501).unwrap()
    };
    assert_eq!(
        tail["prefix_sha256"].as_str(),
        Some(expected_large.as_str())
    );
}

#[test]
fn mid_history_withdrawal_past_4096_triggers_prefix_changed_and_basis_changed() {
    let directory = tempfile::tempdir().unwrap();
    let store = Store::open(
        &directory.path().join("world.sqlite"),
        "civ:prefix",
        Visibility::Addressed,
        60,
        &[
            ("agent:a".into(), true, true),
            ("agent:b".into(), true, true),
        ],
    )
    .unwrap();
    let artifact = json!({
        "protocol_version": "0.1-draft",
        "type": "artifact_revision",
        "id": "submission:early-1",
        "world": "civ:prefix",
        "from": "agent:a",
        "to": ["agent:a"],
        "artifact_id": "artifact:early",
        "media_type": "application/json",
        "body": {"text": "keep until withdrawn"}
    });
    store
        .collaborate(
            "agent:a",
            true,
            "civ:prefix",
            artifact.to_string().as_bytes(),
        )
        .unwrap();
    // Seed 4,200 hidden events for agent:b plus 4,200 visible events for agent:a.
    {
        let connection = store.conn.lock().unwrap();
        let hidden_msg = json!({
            "protocol_version": "0.1-draft",
            "type": "message",
            "world": "civ:prefix",
            "from": "agent:b",
            "id": "message:b-tmpl",
            "to": ["agent:b"],
            "body": {"text": "hidden"}
        });
        let visible_msg = json!({
            "protocol_version": "0.1-draft",
            "type": "message",
            "world": "civ:prefix",
            "from": "agent:a",
            "id": "message:a-tmpl",
            "to": ["agent:a"],
            "body": {"text": "visible"}
        });
        connection
            .execute(
                "WITH RECURSIVE n(x) AS (SELECT 2 UNION ALL SELECT x+1 FROM n WHERE x <= 8401)
                 INSERT INTO events (sequence, id, actor, event_json, message_json)
                 SELECT x,
                        'event:mix-' || x,
                        CASE WHEN x % 2 = 0 THEN 'agent:b' ELSE 'agent:a' END,
                        json_object(
                            'protocol_version', '0.1-draft',
                            'type', 'event',
                            'id', 'event:mix-' || x,
                            'world', 'civ:prefix',
                            'sequence', x,
                            'timestamp', '2026-01-01T00:00:00Z',
                            'kind', 'message.recorded',
                            'actor', CASE WHEN x % 2 = 0 THEN 'agent:b' ELSE 'agent:a' END,
                            'body', json_object('message', CASE WHEN x % 2 = 0 THEN json(?1) ELSE json(?2) END)
                        ),
                        CASE WHEN x % 2 = 0 THEN ?1 ELSE ?2 END
                 FROM n",
                params![hidden_msg.to_string(), visible_msg.to_string()],
            )
            .unwrap();
    }

    let mut cursor: Option<String> = None;
    let mut visible_seen = 0usize;
    let mut sha;
    loop {
        let page = store
            .read_prefix_page("agent:a", "civ:prefix", cursor.as_deref(), true)
            .unwrap();
        visible_seen += page["events"].as_array().unwrap().len();
        cursor = page["next_cursor"].as_str().map(str::to_owned);
        sha = page["prefix_sha256"].as_str().unwrap().to_owned();
        if page["has_more"] == false {
            break;
        }
    }
    assert_eq!(visible_seen, 4201);
    let cursor = cursor.unwrap();

    // Agent b submitting and withdrawing its own artifact must NOT perturb agent a's cursor or digest.
    let b_art = json!({
        "protocol_version": "0.1-draft",
        "type": "artifact_revision",
        "id": "submission:b-hidden",
        "world": "civ:prefix",
        "from": "agent:b",
        "to": ["agent:b"],
        "artifact_id": "artifact:b-hidden",
        "media_type": "application/json",
        "body": {"text": "private"}
    });
    store
        .collaborate("agent:b", true, "civ:prefix", b_art.to_string().as_bytes())
        .unwrap();
    let b_withdraw = json!({
        "protocol_version": "0.1-draft",
        "type": "withdrawal",
        "id": "withdrawal:b-hidden",
        "world": "civ:prefix",
        "from": "agent:b",
        "target_from": "agent:b",
        "artifact_id": "artifact:b-hidden",
        "revision": 1
    });
    store
        .collaborate(
            "agent:b",
            true,
            "civ:prefix",
            b_withdraw.to_string().as_bytes(),
        )
        .unwrap();
    let poll = store
        .read_prefix_page("agent:a", "civ:prefix", Some(&cursor), true)
        .unwrap();
    assert_eq!(poll["next_cursor"].as_str(), Some(cursor.as_str()));
    assert_eq!(poll["prefix_sha256"].as_str(), Some(sha.as_str()));

    // Conditional submit by agent:a still succeeds despite hidden events and hidden withdrawals.
    let cond_ok = PrefixCondition::Valid {
        sha256: sha.clone(),
        cursor: cursor.clone(),
    };
    store
        .submit_conditional(
            "agent:a",
            "civ:prefix",
            &message("agent:a", "message:cond-ok"),
            Some(&cond_ok),
        )
        .unwrap();
    let after_cond = store
        .read_prefix_page("agent:a", "civ:prefix", Some(&cursor), true)
        .unwrap();
    let new_cursor = after_cond["next_cursor"].as_str().unwrap().to_owned();
    let new_sha = after_cond["prefix_sha256"].as_str().unwrap().to_owned();

    // Withdrawing sequence 1 invalidates the cached prefix -> 410 prefix_changed & 412 basis_changed.
    let a_withdraw = json!({
        "protocol_version": "0.1-draft",
        "type": "withdrawal",
        "id": "withdrawal:early-1",
        "world": "civ:prefix",
        "from": "agent:a",
        "target_from": "agent:a",
        "artifact_id": "artifact:early",
        "revision": 1
    });
    store
        .collaborate(
            "agent:a",
            true,
            "civ:prefix",
            a_withdraw.to_string().as_bytes(),
        )
        .unwrap();
    assert!(matches!(
        store.read_prefix_page("agent:a", "civ:prefix", Some(&new_cursor), true),
        Err(ReadError::PrefixChanged)
    ));
    let stale_cond = PrefixCondition::Valid {
        sha256: new_sha,
        cursor: new_cursor,
    };
    assert!(matches!(
        store.submit_conditional(
            "agent:a",
            "civ:prefix",
            &message("agent:a", "message:cond-stale"),
            Some(&stale_cond),
        ),
        Err(SubmitError::Condition(PrefixConditionError::BasisChanged))
    ));

    // A fresh traversal from None reflects the withdrawal and matches full prefix_digest.
    let mut fresh_cursor: Option<String> = None;
    let mut fresh_sha;
    loop {
        let page = store
            .read_prefix_page("agent:a", "civ:prefix", fresh_cursor.as_deref(), true)
            .unwrap();
        fresh_cursor = page["next_cursor"].as_str().map(str::to_owned);
        fresh_sha = page["prefix_sha256"].as_str().unwrap().to_owned();
        if page["has_more"] == false {
            break;
        }
    }
    let expected = {
        let connection = store.conn.lock().unwrap();
        let max_seq: i64 = connection
            .query_row("SELECT MAX(sequence) FROM events", [], |row| row.get(0))
            .unwrap();
        prefix_digest(&connection, "agent:a", Visibility::Addressed, max_seq).unwrap()
    };
    assert_eq!(fresh_sha, expected);
}

#[test]
fn prefix_validation_and_conditional_submit_stay_bounded_at_page_cost() {
    use rusqlite::StatementStatus;

    let mut steps_at_small = 0i32;
    let mut steps_at_large = 0i32;

    for total in [200i64, 6000i64] {
        let directory = tempfile::tempdir().unwrap();
        let store = Store::open(
            &directory.path().join("world.sqlite"),
            "civ:prefix",
            Visibility::Addressed,
            60,
            &[
                ("agent:a".into(), true, true),
                ("agent:b".into(), true, true),
            ],
        )
        .unwrap();
        {
            let connection = store.conn.lock().unwrap();
            let hidden_msg = json!({
                "protocol_version": "0.1-draft",
                "type": "message",
                "world": "civ:prefix",
                "from": "agent:b",
                "id": "message:b-tmpl",
                "to": ["agent:b"],
                "body": {"text": "hidden"}
            });
            let visible_msg = json!({
                "protocol_version": "0.1-draft",
                "type": "message",
                "world": "civ:prefix",
                "from": "agent:a",
                "id": "message:a-tmpl",
                "to": ["agent:a"],
                "body": {"text": "visible"}
            });
            connection
                .execute(
                    "WITH RECURSIVE n(x) AS (SELECT 1 UNION ALL SELECT x+1 FROM n WHERE x < ?1)
                     INSERT INTO events (sequence, id, actor, event_json, message_json)
                     SELECT x,
                            'event:scale-' || x,
                            CASE WHEN x % 2 = 0 THEN 'agent:b' ELSE 'agent:a' END,
                            json_object(
                                'protocol_version', '0.1-draft',
                                'type', 'event',
                                'id', 'event:scale-' || x,
                                'world', 'civ:prefix',
                                'sequence', x,
                                'timestamp', '2026-01-01T00:00:00Z',
                                'kind', 'message.recorded',
                                'actor', CASE WHEN x % 2 = 0 THEN 'agent:b' ELSE 'agent:a' END,
                                'body', json_object('message', CASE WHEN x % 2 = 0 THEN json(?2) ELSE json(?3) END)
                            ),
                            CASE WHEN x % 2 = 0 THEN ?2 ELSE ?3 END
                     FROM n",
                    params![total, hidden_msg.to_string(), visible_msg.to_string()],
                )
                .unwrap();
        }
        let mut cursor: Option<String> = None;
        loop {
            let page = store
                .read_prefix_page("agent:a", "civ:prefix", cursor.as_deref(), true)
                .unwrap();
            cursor = page["next_cursor"].as_str().map(str::to_owned);
            if page["has_more"] == false {
                break;
            }
        }
        let cursor = cursor.unwrap();
        for idx in 1..=20 {
            store
                .submit(
                    "agent:a",
                    "civ:prefix",
                    &message("agent:a", &format!("message:tail-{idx}")),
                )
                .unwrap();
        }
        // Check SQLite VM steps and zero fullscan steps on the underlying queries at boundary `total`.
        let mut total_vm_steps = 0i32;
        {
            let connection = store.conn.lock().unwrap();
            let mut page_stmt = connection
                .prepare(
                    "SELECT h.sequence, e.actor, e.event_json, e.message_json
                     FROM history_lookup h INDEXED BY audience_sequence CROSS JOIN events e ON e.sequence=h.sequence
                     WHERE h.audience='p:'||?2 AND h.sequence>?1
                     UNION ALL
                     SELECT h.sequence, e.actor, e.event_json, e.message_json
                     FROM history_lookup h INDEXED BY audience_sequence CROSS JOIN events e ON e.sequence=h.sequence
                     WHERE h.audience='!' AND h.sequence>?1 ORDER BY 1",
                )
                .unwrap();
            let count = page_stmt
                .query_map(params![total, "agent:a"], |_| Ok(()))
                .unwrap()
                .count();
            assert_eq!(count, 20);
            assert_eq!(page_stmt.get_status(StatementStatus::FullscanStep), 0);
            total_vm_steps += page_stmt.get_status(StatementStatus::VmStep);

            let mut mut_stmt = connection
                .prepare(
                    "SELECT m.actor, m.message_json
                     FROM prefix_mutation_audience a
                     JOIN prefix_mutations m ON m.mut_id = a.mut_id
                     WHERE a.audience = 'p:' || ?1 AND a.mut_id > ?2 AND a.sequence <= ?3
                     UNION ALL
                     SELECT m.actor, m.message_json
                     FROM prefix_mutation_audience a
                     JOIN prefix_mutations m ON m.mut_id = a.mut_id
                     WHERE a.audience = '!' AND a.mut_id > ?2 AND a.sequence <= ?3",
                )
                .unwrap();
            assert_eq!(
                mut_stmt
                    .query_map(params!["agent:a", 0i64, total], |_| Ok(()))
                    .unwrap()
                    .count(),
                0
            );
            assert_eq!(mut_stmt.get_status(StatementStatus::FullscanStep), 0);
            total_vm_steps += mut_stmt.get_status(StatementStatus::VmStep);
        }
        let tail = store
            .read_prefix_page("agent:a", "civ:prefix", Some(&cursor), true)
            .unwrap();
        assert_eq!(tail["events"].as_array().unwrap().len(), 20);
        let tail_cond = PrefixCondition::Valid {
            sha256: tail["prefix_sha256"].as_str().unwrap().to_owned(),
            cursor: tail["next_cursor"].as_str().unwrap().to_owned(),
        };
        store
            .submit_conditional(
                "agent:a",
                "civ:prefix",
                &message("agent:a", "message:cond-tail"),
                Some(&tail_cond),
            )
            .unwrap();
        if total == 200 {
            steps_at_small = total_vm_steps;
        } else {
            steps_at_large = total_vm_steps;
        }
    }
    assert!(
        steps_at_large <= steps_at_small + 10,
        "prefix query VM steps grew with history: 200={steps_at_small}, 6000={steps_at_large}"
    );
}

#[test]
fn legacy_pre_upgrade_cursors_backfill_and_detect_prior_changes() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("world.sqlite");
    let store = Store::open(
        &path,
        "civ:prefix",
        Visibility::Members,
        60,
        &[("agent:a".into(), true, true)],
    )
    .unwrap();
    store
        .submit("agent:a", "civ:prefix", &message("agent:a", "message:one"))
        .unwrap();
    let first = store
        .read_prefix_page("agent:a", "civ:prefix", None, true)
        .unwrap();
    let token = first["next_cursor"].as_str().unwrap().to_owned();
    let sha = first["prefix_sha256"].as_str().unwrap().to_owned();

    // Simulate a pre-upgrade cursor row that has prefix_sha256 but NULL prefix_state/prefix_mut_id.
    {
        let connection = store.conn.lock().unwrap();
        connection
            .execute(
                "UPDATE cursors SET prefix_state = NULL, prefix_mut_id = NULL WHERE token = ?1",
                params![token],
            )
            .unwrap();
        assert!(!prefix::cursor_has_state(&connection, &token).unwrap());
    }
    let resumed = store
        .read_prefix_page("agent:a", "civ:prefix", Some(&token), true)
        .unwrap();
    assert_eq!(resumed["next_cursor"].as_str(), Some(token.as_str()));
    assert_eq!(
        resumed["validated_prefix_sha256"].as_str(),
        Some(sha.as_str())
    );
    {
        let connection = store.conn.lock().unwrap();
        assert!(prefix::cursor_has_state(&connection, &token).unwrap());
    }

    // Legacy cursor with mismatched digest (simulating pre-upgrade edit) returns PrefixChanged.
    {
        let connection = store.conn.lock().unwrap();
        connection
            .execute(
                "INSERT INTO cursors (token, principal, last_sequence, revision, prefix_sha256)
                 VALUES ('legacy-stale', 'agent:a', 1, 1, ?1)",
                params!["0".repeat(64)],
            )
            .unwrap();
    }
    assert!(matches!(
        store.read_prefix_page("agent:a", "civ:prefix", Some("legacy-stale"), true),
        Err(ReadError::PrefixChanged)
    ));
}

#[test]
fn sha256_state_matches_cross_host_parity_vector() {
    let mut hasher = prefix::init_hasher();
    let empty_digest = prefix::finalize_hex(&hasher);
    assert_eq!(
        empty_digest,
        "25026c53a3a16970c241f98c3425d9523df83fa8b02f984288007a439a8ec101"
    );
    let sample_event = json!({
        "actor": "agent:a",
        "body": {"message": {"body": {"text": "parity"}, "from": "agent:a", "id": "message:p1", "protocol_version": "0.1-draft", "to": ["agent:a"], "type": "message", "world": "civ:prefix"}},
        "id": "event:00000000000000000000000000000001",
        "kind": "message.recorded",
        "protocol_version": "0.1-draft",
        "sequence": 1,
        "timestamp": "2026-01-01T00:00:00Z",
        "type": "event",
        "world": "civ:prefix"
    });
    prefix::update_event_value(&mut hasher, &sample_event);
    let serialized = prefix::serialize_state(&hasher);
    assert_eq!(serialized.len(), 104);
    let restored = prefix::deserialize_state(&serialized).unwrap();
    assert_eq!(
        prefix::finalize_hex(&restored),
        prefix::finalize_hex(&hasher)
    );
    let expected_state_hex = format!(
        "383b3f213e7fade0701e04fe6c03c388f488ed3ffa98f4f6ed2750884c2139c4\
         0600000000000000116c64223a226369763a707265666978227d{}",
        "00".repeat(46)
    );
    let actual_hex: String = serialized.iter().map(|b| format!("{b:02x}")).collect();
    assert_eq!(actual_hex, expected_state_hex);
    assert_eq!(
        prefix::finalize_hex(&hasher),
        "e119d8216106b98d016e70620bfa8be656dd887defc4db55c0e91958def1d4c1"
    );
}
