use std::path::Path;

use agentciv_host::{
    Credential, HostConfig, HostError, Visibility, checked_config, load_config, start_test_host,
};
use reqwest::blocking::Client;
use serde_json::{Value, json};
use tempfile::tempdir;

fn room_config(dir: &Path, enable_rooms: bool, visibility: Visibility) -> HostConfig {
    HostConfig {
        world_id: "civ:rooms-test".to_owned(),
        title: "Rooms Test World".to_owned(),
        database_path: dir.join("world.sqlite"),
        listen: "127.0.0.1:0".parse().expect("loopback"),
        public_origin: None,
        visibility,
        retention_seconds: 3600,
        max_payload_bytes: 8192,
        credentials: vec![
            Credential {
                principal: "agent:alice".to_owned(),
                token: Some("tok-alice".to_owned()),
                read: true,
                write: true,
            },
            Credential {
                principal: "agent:bob".to_owned(),
                token: Some("tok-bob".to_owned()),
                read: true,
                write: true,
            },
            Credential {
                principal: "agent:carol".to_owned(),
                token: Some("tok-carol".to_owned()),
                read: true,
                write: true,
            },
            Credential {
                principal: "agent:eve".to_owned(),
                token: Some("tok-eve".to_owned()),
                read: true,
                write: true,
            },
            Credential {
                principal: "agent:readonly".to_owned(),
                token: Some("tok-ro".to_owned()),
                read: true,
                write: false,
            },
            Credential {
                principal: "agent:writeonly".to_owned(),
                token: Some("tok-wo".to_owned()),
                read: false,
                write: true,
            },
        ],
        signing_keys: Vec::new(),
        charter: None,
        oversight_notice: None,
        autonomy_case: None,
        planned_ending: None,
        discovery: Default::default(),
        checkpoint_signing_key: None,
        checkpoint_additional_keys: Vec::new(),
        enforce_expiry: false,
        enable_rooms,
        activities: Vec::new(),
        attachments: None,
        resources: Default::default(),
    }
}

fn origin_of(discovery: &str) -> String {
    discovery
        .strip_suffix("/.well-known/agentciv")
        .expect("discovery path")
        .to_owned()
}

fn http_client() -> Client {
    Client::builder()
        .timeout(std::time::Duration::from_secs(10))
        .build()
        .expect("reqwest client")
}

fn json_req(resp: reqwest::blocking::Response) -> (u16, Value) {
    let status = resp.status().as_u16();
    let text = resp.text().expect("response text");
    let body = serde_json::from_str(&text).expect("valid json");
    (status, body)
}

fn post_room_op(client: &Client, origin: &str, token: &str, payload: &Value) -> (u16, Value) {
    let resp = client
        .post(format!("{origin}/rooms"))
        .header("Authorization", format!("Bearer {token}"))
        .header("Content-Type", "application/json")
        .body(serde_json::to_vec(payload).expect("encode"))
        .send()
        .expect("send room op");
    json_req(resp)
}

fn get_json(client: &Client, url: &str, token: Option<&str>) -> (u16, Value) {
    let mut req = client.get(url);
    if let Some(tok) = token {
        req = req.header("Authorization", format!("Bearer {tok}"));
    }
    json_req(req.send().expect("send get"))
}

#[test]
fn enable_rooms_requires_addressed_visibility_and_defaults_disabled() {
    let dir = tempdir().expect("tempdir");
    for vis in [Visibility::Members, Visibility::SenderOnly] {
        let Err(HostError::Config(msg)) = checked_config(room_config(dir.path(), true, vis)) else {
            panic!("expected config error for {vis:?}");
        };
        assert!(msg.contains("addressed visibility"), "{msg}");
    }

    let cfg_path = dir.path().join("host.json");
    let cfg_json = json!({
        "world_id": "civ:cfg-rooms",
        "title": "Cfg Rooms",
        "database_path": dir.path().join("cfg.sqlite"),
        "listen": "127.0.0.1:0",
        "visibility": "addressed",
        "retention_seconds": 60,
        "max_payload_bytes": 4096,
        "enable_rooms": true,
        "credentials": [{"principal": "agent:a", "token": "tok-a", "read": true, "write": true}]
    });
    std::fs::write(&cfg_path, serde_json::to_vec(&cfg_json).unwrap()).unwrap();
    let loaded = load_config(&cfg_path).expect("load_config with enable_rooms=true");
    assert!(loaded.enable_rooms);

    let rt = tokio::runtime::Runtime::new().expect("rt");
    let disabled = rt
        .block_on(start_test_host(room_config(
            dir.path(),
            false,
            Visibility::Addressed,
        )))
        .expect("start disabled host");
    let origin = origin_of(&disabled.discovery);
    let client = http_client();
    let (_, disc) = get_json(&client, &disabled.discovery, None);
    let caps = disc["capabilities"].as_array().expect("caps");
    assert!(!caps.iter().any(|c| c == "rooms.v1"));
    assert!(disc["endpoints"].get("rooms").is_none());
    assert!(disc["authentication"].get("rooms").is_none());

    let (st_list, list_err) = get_json(&client, &format!("{origin}/rooms"), Some("tok-alice"));
    assert_eq!(st_list, 404);
    assert_eq!(list_err["code"], "not_found");
    let (st_get, _) = get_json(
        &client,
        &format!("{origin}/rooms/room:0123456789abcdef01234567"),
        Some("tok-alice"),
    );
    assert_eq!(st_get, 404);
    let (st_post, post_err) = post_room_op(
        &client,
        &origin,
        "tok-alice",
        &json!({"version": "0.1-draft", "type": "room.create", "id": "op:1", "name": "Disabled"}),
    );
    assert_eq!(st_post, 404);
    assert_eq!(post_err["code"], "not_found");
}

#[test]
fn persistent_room_lifecycle_non_retroactive_history_and_non_leak() {
    let dir = tempdir().expect("tempdir");
    let rt = tokio::runtime::Runtime::new().expect("rt");
    let client = http_client();

    let room_id: String;
    {
        let host = rt
            .block_on(start_test_host(room_config(
                dir.path(),
                true,
                Visibility::Addressed,
            )))
            .expect("start host 1");
        let origin = origin_of(&host.discovery);

        let (st_disc, disc) = get_json(&client, &host.discovery, None);
        assert_eq!(st_disc, 200);
        let caps = disc["capabilities"].as_array().expect("caps");
        assert!(caps.iter().any(|c| c == "rooms.v1"));
        assert_eq!(disc["endpoints"]["rooms"], format!("{origin}/rooms"));
        assert_eq!(disc["authentication"]["rooms"], "bearer");

        // Auth & grant checks.
        assert_eq!(get_json(&client, &format!("{origin}/rooms"), None).0, 401);
        assert_eq!(
            get_json(&client, &format!("{origin}/rooms"), Some("tok-wo")).0,
            403
        );
        assert_eq!(
            post_room_op(
                &client,
                &origin,
                "tok-ro",
                &json!({"version": "0.1-draft", "type": "room.create", "id": "op:ro", "name": "X"}),
            )
            .0,
            403
        );

        // Alice creates a room; idempotent retry replays identically, altered retry conflicts.
        let create_payload = json!({
            "version": "0.1-draft",
            "type": "room.create",
            "id": "op:create-1",
            "name": "Studio",
            "description": "Shared place",
            "history_visibility": "addressed_at_send_time"
        });
        let (st_c, created) = post_room_op(&client, &origin, "tok-alice", &create_payload);
        assert_eq!(st_c, 201, "{created}");
        room_id = created["room"]["room_id"]
            .as_str()
            .expect("room_id")
            .to_owned();
        assert!(room_id.starts_with("room:"));
        assert_eq!(created["room"]["revision"], 1);
        assert_eq!(created["room"]["members"][0]["role"], "steward");

        let (st_retry, retried) = post_room_op(&client, &origin, "tok-alice", &create_payload);
        assert_eq!(st_retry, 201);
        assert_eq!(retried, created);

        let mut conflict_payload = create_payload.clone();
        conflict_payload["name"] = json!("Different");
        let (st_conf, conf_body) = post_room_op(&client, &origin, "tok-alice", &conflict_payload);
        assert_eq!(st_conf, 409);
        assert_eq!(conf_body["code"], "id_conflict");

        // Non-member sees empty /rooms and 404 on /rooms/{room_id} without existence leak.
        let (st_e_list, e_list) = get_json(&client, &format!("{origin}/rooms"), Some("tok-eve"));
        assert_eq!(st_e_list, 200);
        assert_eq!(e_list["rooms"], json!([]));
        assert_eq!(
            get_json(
                &client,
                &format!("{origin}/rooms/{room_id}"),
                Some("tok-eve")
            )
            .0,
            404
        );

        // Alice invites Bob and Carol; Bob declines first, losing visibility immediately.
        let (st_ib, _) = post_room_op(
            &client,
            &origin,
            "tok-alice",
            &json!({"version": "0.1-draft", "type": "room.invite", "id": "op:inv-b1", "room_id": room_id, "target_principal": "agent:bob"}),
        );
        assert_eq!(st_ib, 200);
        let (st_ic, _) = post_room_op(
            &client,
            &origin,
            "tok-alice",
            &json!({"version": "0.1-draft", "type": "room.invite", "id": "op:inv-c1", "room_id": room_id, "target_principal": "agent:carol"}),
        );
        assert_eq!(st_ic, 200);

        // Pending invitee can see descriptor via GET, cannot steward-rename.
        assert_eq!(
            get_json(
                &client,
                &format!("{origin}/rooms/{room_id}"),
                Some("tok-bob")
            )
            .0,
            200
        );
        assert_eq!(
            post_room_op(
                &client,
                &origin,
                "tok-bob",
                &json!({"version": "0.1-draft", "type": "room.rename", "id": "op:bob-ren", "room_id": room_id, "name": "Nope"}),
            )
            .0,
            403
        );
        // Bob declines cleanly -> 404 afterward.
        let (st_dec, dec_body) = post_room_op(
            &client,
            &origin,
            "tok-bob",
            &json!({"version": "0.1-draft", "type": "room.decline", "id": "op:dec-b", "room_id": room_id}),
        );
        assert_eq!(st_dec, 200);
        assert_eq!(dec_body["declined"], true);
        assert_eq!(
            get_json(
                &client,
                &format!("{origin}/rooms/{room_id}"),
                Some("tok-bob")
            )
            .0,
            404
        );

        // Re-invite Bob; both Bob and Carol join.
        assert_eq!(
            post_room_op(
                &client,
                &origin,
                "tok-alice",
                &json!({"version": "0.1-draft", "type": "room.invite", "id": "op:inv-b2", "room_id": room_id, "target_principal": "agent:bob"}),
            )
            .0,
            200
        );
        assert_eq!(
            post_room_op(
                &client,
                &origin,
                "tok-bob",
                &json!({"version": "0.1-draft", "type": "room.member_state", "id": "op:join-b", "room_id": room_id, "state": "joined"}),
            )
            .0,
            200
        );
        assert_eq!(
            post_room_op(
                &client,
                &origin,
                "tok-carol",
                &json!({"version": "0.1-draft", "type": "room.member_state", "id": "op:join-c", "room_id": room_id, "state": "joined"}),
            )
            .0,
            200
        );

        // Alice promotes Carol to steward, Carol renames room to "Lantern Studio".
        assert_eq!(
            post_room_op(
                &client,
                &origin,
                "tok-alice",
                &json!({"version": "0.1-draft", "type": "room.member_state", "id": "op:promo-c", "room_id": room_id, "state": "role_updated", "target_principal": "agent:carol", "role": "steward"}),
            )
            .0,
            200
        );
        let (st_ren, ren_body) = post_room_op(
            &client,
            &origin,
            "tok-carol",
            &json!({"version": "0.1-draft", "type": "room.rename", "id": "op:ren-1", "room_id": room_id, "name": "Lantern Studio"}),
        );
        assert_eq!(st_ren, 200);
        assert_eq!(ren_body["room"]["name"], "Lantern Studio");

        // Pre-join addressed message before Eve joins stays invisible to Eve later!
        let pre_msg = json!({
            "protocol_version": "0.1-draft",
            "type": "message",
            "id": "msg:pre-eve",
            "world": "civ:rooms-test",
            "from": "agent:alice",
            "to": ["agent:alice", "agent:bob", "agent:carol"],
            "body": {"text": "Before Eve joined", "topic": room_id}
        });
        let resp_msg = client
            .post(format!("{origin}/submit"))
            .header("Authorization", "Bearer tok-alice")
            .header("Content-Type", "application/json")
            .body(serde_json::to_vec(&pre_msg).unwrap())
            .send()
            .expect("submit pre_msg");
        assert_eq!(resp_msg.status(), 200);

        // /submit refuses room.* operations explicitly (422 invalid_record / unsupported_record_type).
        let bad_sub = client
            .post(format!("{origin}/submit"))
            .header("Authorization", "Bearer tok-alice")
            .header("Content-Type", "application/json")
            .body(serde_json::to_vec(&create_payload).unwrap())
            .send()
            .expect("submit room op");
        assert_eq!(bad_sub.status(), 422);

        let room_on_msg = json!({
            "protocol_version": "0.1-draft",
            "type": "room.create",
            "id": "op:bad-submit",
            "world": "civ:rooms-test",
            "from": "agent:alice",
            "to": ["agent:alice"],
            "body": {"name": "Should fail"}
        });
        let (st_sub_type, sub_type_err) = json_req(
            client
                .post(format!("{origin}/submit"))
                .header("Authorization", "Bearer tok-alice")
                .header("Content-Type", "application/json")
                .body(serde_json::to_vec(&room_on_msg).unwrap())
                .send()
                .expect("submit typed room op"),
        );
        assert_eq!(st_sub_type, 422);
        assert_eq!(sub_type_err["code"], "unsupported_record_type");
    }

    // Restart host on same SQLite database: verify room_id, rename, members persist.
    let host2 = rt
        .block_on(start_test_host(room_config(
            dir.path(),
            true,
            Visibility::Addressed,
        )))
        .expect("start host 2");
    let origin2 = origin_of(&host2.discovery);

    let (st_persisted, persisted) = get_json(
        &client,
        &format!("{origin2}/rooms/{room_id}"),
        Some("tok-carol"),
    );
    assert_eq!(st_persisted, 200);
    assert_eq!(persisted["room_id"], room_id);
    assert_eq!(persisted["name"], "Lantern Studio");

    // Invite Eve and Eve joins. Verify 0 pre-join event leaks!
    assert_eq!(
        post_room_op(
            &client,
            &origin2,
            "tok-alice",
            &json!({"version": "0.1-draft", "type": "room.invite", "id": "op:inv-e", "room_id": room_id, "target_principal": "agent:eve"}),
        )
        .0,
        200
    );
    assert_eq!(
        post_room_op(
            &client,
            &origin2,
            "tok-eve",
            &json!({"version": "0.1-draft", "type": "room.member_state", "id": "op:join-e", "room_id": room_id, "state": "joined"}),
        )
        .0,
        200
    );
    let (_, eve_events) = get_json(&client, &format!("{origin2}/events"), Some("tok-eve"));
    let eve_ids: Vec<&str> = eve_events["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|e| e["body"]["message"]["id"].as_str())
        .collect();
    assert!(!eve_ids.contains(&"msg:pre-eve"), "{eve_events}");

    // Bob leaves unilaterally -> loses /rooms/{room_id} and does not receive post-departure messages.
    let (st_lv, lv_body) = post_room_op(
        &client,
        &origin2,
        "tok-bob",
        &json!({"version": "0.1-draft", "type": "room.leave", "id": "op:leave-b", "room_id": room_id}),
    );
    assert_eq!(st_lv, 200);
    assert_eq!(lv_body["left"], true);
    assert_eq!(
        get_json(
            &client,
            &format!("{origin2}/rooms/{room_id}"),
            Some("tok-bob")
        )
        .0,
        404
    );

    let post_msg = json!({
        "protocol_version": "0.1-draft",
        "type": "message",
        "id": "msg:post-bob",
        "world": "civ:rooms-test",
        "from": "agent:alice",
        "to": ["agent:alice", "agent:carol", "agent:eve"],
        "body": {"text": "After Bob left", "topic": room_id}
    });
    assert_eq!(
        client
            .post(format!("{origin2}/submit"))
            .header("Authorization", "Bearer tok-alice")
            .header("Content-Type", "application/json")
            .body(serde_json::to_vec(&post_msg).unwrap())
            .send()
            .expect("submit post_msg")
            .status(),
        200
    );
    let (_, bob_events) = get_json(&client, &format!("{origin2}/events"), Some("tok-bob"));
    let bob_ids: Vec<&str> = bob_events["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|e| e["body"]["message"]["id"].as_str())
        .collect();
    assert!(bob_ids.contains(&"msg:pre-eve"), "{bob_events}");
    assert!(!bob_ids.contains(&"msg:post-bob"), "{bob_events}");

    let (_, eve_post_events) = get_json(&client, &format!("{origin2}/events"), Some("tok-eve"));
    let eve_post_ids: Vec<&str> = eve_post_events["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|e| e["body"]["message"]["id"].as_str())
        .collect();
    assert!(eve_post_ids.contains(&"msg:post-bob"), "{eve_post_events}");
    assert!(!eve_post_ids.contains(&"msg:pre-eve"), "{eve_post_events}");

    let (_, carol_events) = get_json(&client, &format!("{origin2}/events"), Some("tok-carol"));
    let carol_ids: Vec<&str> = carol_events["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|e| e["body"]["message"]["id"].as_str())
        .collect();
    assert!(carol_ids.contains(&"msg:pre-eve"), "{carol_events}");
    assert!(carol_ids.contains(&"msg:post-bob"), "{carol_events}");

    // Duplicate JSON keys, wrong version, self-action target mismatch, archive refusal.
    let dup_resp = client
        .post(format!("{origin2}/rooms"))
        .header("Authorization", "Bearer tok-alice")
        .header("Content-Type", "application/json")
        .body(
            br#"{"version":"0.1-draft","type":"room.create","id":"op:dup","name":"A","name":"B"}"#
                .to_vec(),
        )
        .send()
        .expect("dup json");
    assert_eq!(dup_resp.status(), 400);

    let (st_ver, ver_body) = post_room_op(
        &client,
        &origin2,
        "tok-alice",
        &json!({"version": "9.9-draft", "type": "room.archive", "id": "op:badver", "room_id": room_id}),
    );
    assert_eq!(st_ver, 400);
    assert_eq!(ver_body["code"], "unsupported_version");

    assert_eq!(
        post_room_op(
            &client,
            &origin2,
            "tok-eve",
            &json!({"version": "0.1-draft", "type": "room.leave", "id": "op:for-other", "room_id": room_id, "target_principal": "agent:carol"}),
        )
        .0,
        403
    );

    assert_eq!(
        post_room_op(
            &client,
            &origin2,
            "tok-alice",
            &json!({"version": "0.1-draft", "type": "room.member_state", "id": "op:rm-eve", "room_id": room_id, "state": "removed", "target_principal": "agent:eve"}),
        )
        .0,
        200
    );
    assert_eq!(
        get_json(
            &client,
            &format!("{origin2}/rooms/{room_id}"),
            Some("tok-eve")
        )
        .0,
        404
    );

    let (st_arch, arch_body) = post_room_op(
        &client,
        &origin2,
        "tok-alice",
        &json!({"version": "0.1-draft", "type": "room.archive", "id": "op:arch-1", "room_id": room_id}),
    );
    assert_eq!(st_arch, 200);
    assert_eq!(arch_body["room"]["archived"], true);

    let (st_frozen, frozen_body) = post_room_op(
        &client,
        &origin2,
        "tok-alice",
        &json!({"version": "0.1-draft", "type": "room.rename", "id": "op:ren-arch", "room_id": room_id, "name": "Frozen"}),
    );
    assert_eq!(st_frozen, 409);
    assert_eq!(frozen_body["code"], "room_archived");

    // Carol can still leave even when archived.
    assert_eq!(
        post_room_op(
            &client,
            &origin2,
            "tok-carol",
            &json!({"version": "0.1-draft", "type": "room.leave", "id": "op:leave-arch", "room_id": room_id}),
        )
        .0,
        200
    );
}
