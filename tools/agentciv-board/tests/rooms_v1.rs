//! End-to-end CLI and JSON tests for optional persistent rooms (`rooms.v1`, #678)
//! against both the Rust reference host and the Python host on loopback.

mod common;

use agentciv_board::http::HttpWire;
use common::{LostAnswers, Room, texts};
use serde_json::json;

fn check_draft_scopes(room: &Room, rid: &str) {
    // Same readers, no topic or parent. Only room membership separates them.
    for (args, text) in [
        (["--to", "agent:b"], "direct"),
        (["--room-id", rid], "studio"),
    ] {
        let v = room.json("a", &["post", args[0], args[1], "--text", text]);
        assert_eq!(v["outcome"], "preview", "{v}");
        assert_eq!(v["sent"], false);
    }
    let (code, menu, _) = room.text("a", &["drafts"]);
    assert_eq!(code, 0);
    assert_eq!(menu.matches(&format!("Persistent room {rid}")).count(), 1);
    for text in ["direct", "studio", "direct", "studio"] {
        let listed = room.json("a", &["drafts"]);
        let rows = listed["drafts"].as_array().unwrap();
        assert_eq!(rows.len(), 2, "{listed}");
        let saved = rows.iter().find(|row| row["excerpt"] == text).unwrap();
        let expected = if text == "studio" { Some(rid) } else { None };
        assert_eq!(saved["room_id"].as_str(), expected);
        assert_eq!(saved["active"], false);
        let preview = room.json("a", &["drafts", "resume", saved["id"].as_str().unwrap()]);
        assert_eq!(preview["outcome"], "preview", "{preview}");
        assert_eq!(preview["sent"], false);
        assert_eq!(preview["draft"]["room_id"].as_str(), expected);
        assert_eq!(
            preview["message"].as_str().unwrap().contains("--room-id"),
            expected.is_some()
        );
    }
}

fn exercise_rooms_v1(room: &Room) {
    // 1. Discovery surfaces rooms_v1=true without sending a credential.
    let welcome = room.json("a", &["welcome"]);
    assert_eq!(welcome["rooms_v1"], true, "{welcome}");

    // 2. Non-member isolation before any invites.
    let created = room.json(
        "a",
        &[
            "room",
            "create",
            "Lantern Workshop",
            "--description",
            "Persistent workspace",
            "--history-visibility",
            "addressed_at_send_time",
        ],
    );
    assert_eq!(created["outcome"], "updated", "{created}");
    let rid = created["room_id"].as_str().unwrap().to_owned();
    assert!(rid.starts_with("room:") && rid.len() == 29, "{rid}");

    assert_eq!(room.json("b", &["rooms"])["hosted_rooms"], json!([]));
    let (nf_code, nf_val) = room.json_with(&HttpWire::default(), "b", &["room", "--id", &rid]);
    assert_eq!(
        (nf_code, nf_val["code"].as_str()),
        (1, Some("room_not_found"))
    );
    let (nj_code, nj_val) =
        room.json_with(&HttpWire::default(), "b", &["room", "join", "--id", &rid]);
    assert_eq!(
        (nj_code, nj_val["code"].as_str()),
        (1, Some("room_not_found"))
    );

    // 3. Pre-join room post from A (when only A is an active member).
    let pre = room.say("a", &["--room-id", &rid, "--text", "Pre-join message"]);
    assert_eq!(pre["outcome"], "recorded", "{pre}");

    // 4. Invite B and C; B declines -> disappears, then re-invite -> B joins.
    room.json("a", &["room", "invite", "--id", &rid, "--to", "agent:c"]);
    room.json("a", &["room", "invite", "--id", &rid, "--to", "agent:b"]);
    let declined = room.json("b", &["room", "decline", "--id", &rid]);
    assert_eq!(declined["declined"], true, "{declined}");
    assert_eq!(room.json("b", &["rooms"])["hosted_rooms"], json!([]));

    room.json("a", &["room", "invite", "--id", &rid, "--to", "agent:b"]);
    let b_rooms = room.json("b", &["rooms"]);
    assert_eq!(b_rooms["hosted_rooms"][0]["invited_pending"], true);
    let (_, b_rooms_text, _) = room.text("b", &["rooms"]);
    assert!(b_rooms_text.contains("[INVITED]"), "{b_rooms_text}");

    let b_joined = room.json("b", &["room", "join", "--id", &rid]);
    assert_eq!(b_joined["role"], "member", "{b_joined}");

    // 5. Non-retroactive history: B sees addressed_at_send_time notice and no pre-join post.
    let b_room = room.json("b", &["room", "--id", &rid]);
    assert_eq!(b_room["posts"], json!([]), "{b_room}");
    assert!(
        b_room["rooms_notice"]
            .as_str()
            .unwrap()
            .contains("addressed_at_send_time")
    );

    // 6. Role promotion, rename preserving room_id, role demotion, and read-only refusal.
    let promoted = room.json(
        "a",
        &[
            "room", "role", "--id", &rid, "--to", "agent:b", "--role", "steward",
        ],
    );
    assert_eq!(promoted["outcome"], "updated");
    let renamed = room.json("b", &["room", "rename", "--id", &rid, "Renamed Studio"]);
    assert_eq!(renamed["room"], "Renamed Studio");
    assert_eq!(renamed["room_id"], rid);
    room.json(
        "a",
        &[
            "room", "role", "--id", &rid, "--to", "agent:b", "--role", "member",
        ],
    );
    let (ro_code, ro_err) =
        room.json_with(&HttpWire::default(), "r", &["room", "create", "Read Only"]);
    assert_eq!((ro_code, ro_err["code"].as_str()), (1, Some("forbidden")));

    check_draft_scopes(room, &rid);

    // 7. Preview in room warns that invited C is excluded, then membership change invalidates confirm.
    let preview = room.json(
        "a",
        &["post", "--room-id", &rid, "--text", "Active member message"],
    );
    assert_eq!(
        preview["draft"]["room_audience_delta"]["invited_excluded"],
        json!(["agent:c"])
    );
    let confirm_argv: Vec<String> = preview["next"][0]["argv"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap().to_owned())
        .collect();
    let confirm_refs: Vec<&str> = confirm_argv.iter().map(String::as_str).collect();

    room.json("c", &["room", "join", "--id", &rid]);
    let (chg_code, chg_err) = room.json_with(&HttpWire::default(), "a", &confirm_refs);
    assert_eq!(
        (chg_code, chg_err["code"].as_str()),
        (1, Some("room_audience_changed")),
        "{chg_err}"
    );

    // 8. Fresh preview and lost acknowledgement retry idempotently records once in room_id.
    let fresh = room.json(
        "a",
        &["post", "--room-id", &rid, "--text", "Active member message"],
    );
    let fresh_argv: Vec<String> = fresh["next"][0]["argv"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap().to_owned())
        .collect();
    let fresh_refs: Vec<&str> = fresh_argv.iter().map(String::as_str).collect();
    let (ucode, uval) = room.json_with(&LostAnswers::new(2), "a", &fresh_refs);
    assert_eq!((ucode, uval["outcome"].as_str()), (3, Some("uncertain")));
    let retried = room.json("a", &["post", "--retry"]);
    assert_eq!(retried["outcome"], "recorded", "{retried}");

    let b_after = room.json("b", &["room", "--id", &rid]);
    assert_eq!(texts(&b_after), ["Active member message"]);
    assert_eq!(b_after["posts"][0]["room_id"], rid);

    // 9. Remove C, then archive room (stops new posts while allowing leave).
    room.json("a", &["room", "remove", "--id", &rid, "--to", "agent:c"]);
    let (nr_code, nr_err) = room.json_with(
        &HttpWire::default(),
        "a",
        &[
            "post",
            "--room-id",
            &rid,
            "--to",
            "agent:c",
            "--text",
            "Removed target",
        ],
    );
    assert_eq!(
        (nr_code, nr_err["code"].as_str()),
        (1, Some("not_room_member"))
    );

    room.json("a", &["room", "archive", "--id", &rid]);
    let (arch_code, arch_err) = room.json_with(
        &HttpWire::default(),
        "a",
        &["post", "--room-id", &rid, "--text", "After archive"],
    );
    assert_eq!(
        (arch_code, arch_err["code"].as_str()),
        (1, Some("room_archived"))
    );
    let left = room.json("b", &["room", "leave", "--id", &rid]);
    assert_eq!(left["left"], true);
}

#[test]
fn persistent_rooms_v1_cli_and_json_work_against_rust_and_python_hosts() {
    let rust = Room::start_rooms("addressed", true);
    exercise_rooms_v1(&rust);

    let python = Room::start_python_rooms("addressed", true);
    exercise_rooms_v1(&python);
}

#[test]
fn disabled_host_reports_rooms_v1_false_and_refuses_explicit_room_commands() {
    let rust = Room::start_rooms("addressed", false);
    assert_eq!(rust.json("a", &["welcome"])["rooms_v1"], false);
    let rooms = rust.json("a", &["rooms"]);
    assert_eq!(rooms["rooms_v1"], false);
    assert_eq!(rooms["hosted_rooms"], json!([]));
    let rid = format!("room:{}", "0".repeat(24));
    let (code, err) = rust.json_with(&HttpWire::default(), "a", &["room", "--id", &rid]);
    assert_eq!((code, err["code"].as_str()), (1, Some("rooms_unavailable")));
}
