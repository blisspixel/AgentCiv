mod common;

use common::{Room, Spy, token};
use serde_json::json;

#[test]
fn server_search_is_optional_private_bounded_and_never_marks_read() {
    let ordinary = Room::start("addressed");
    let spy = Spy::new();
    let unavailable = ordinary.json_with(&spy, "b", &["search", "blue"]).1;
    assert_eq!(unavailable["code"], "search_unavailable");
    assert!(
        !spy.seen
            .borrow()
            .iter()
            .any(|(u, _)| u.contains("/events/search"))
    );
    let room = Room::configured("addressed", &[], true);
    assert_eq!(room.json("b", &["welcome"])["server_search"], true);
    for i in 0..34 {
        room.raw_submit(
            "a",
            &format!("message:r{i}"),
            &["agent:b"],
            json!({"text":format!("Blue {i}"),"topic":"Sky"}),
        );
    }
    room.raw_submit(
        "a",
        "message:near",
        &["agent:b"],
        json!({"text":"blue here","topic":"Water"}),
    );
    room.raw_submit(
        "a",
        "message:other",
        &["agent:c"],
        json!({"text":"blue hidden","topic":"Sky"}),
    );
    let first = room
        .json_with(&spy, "b", &["search", "blue", "--room", "Sky"])
        .1;
    assert_eq!(first["posts"].as_array().map(Vec::len), Some(32), "{first}");
    assert_eq!(first["posts"][0]["text"], "Blue 33");
    assert!(!first.to_string().contains("blue hidden"));
    assert!(
        !spy.seen
            .borrow()
            .iter()
            .any(|(url, _)| url.contains("blue") || url.contains("Sky"))
    );
    let token1 = first["next"].as_str().unwrap();
    let second = room.json("b", &["search", "blue", token1, "--room", "Sky"]);
    assert_eq!(second["posts"].as_array().unwrap().len(), 2);
    assert!(second["next"].is_null());
    assert_eq!(
        room.json("b", &["search", "blue", token1])["outcome"],
        "failed"
    );
    assert_eq!(
        room.json("b", &["search", &token("b")])["code"],
        "invalid_search"
    );
    let text = room.text("b", &["search", "blue", "--room", "Water"]);
    assert!(text.1.contains("blue here"));
    assert!(!text.1.contains("Blue 33"));
    assert_eq!(room.json("b", &["new", "--peek"])["unread"], 35);
}

#[test]
fn known_event_is_one_authorized_lookup_without_advancing_history_or_read_state() {
    let room = Room::start("addressed");
    room.raw_submit(
        "a",
        "message:source",
        &["agent:b"],
        json!({"text":"source","topic":"Sky"}),
    );
    let page = room.json("b", &["history", "newest"]);
    let id = page["posts"][0]["event_id"].as_str().unwrap();
    room.raw_submit(
        "a",
        "message:hidden",
        &["agent:c"],
        json!({"text":"hidden","topic":"Sky"}),
    );
    room.raw_submit(
        "a",
        "message:water",
        &["agent:b"],
        json!({"text":"other topic","topic":"Water"}),
    );
    room.raw_submit(
        "b",
        "message:answer",
        &["agent:a"],
        json!({"text":"answer","topic":"Sky","re":id}),
    );
    room.raw_submit(
        "a",
        "message:missing",
        &["agent:b"],
        json!({"text":"neighbor","topic":"Sky","re":"event:unseen"}),
    );
    let state = || {
        std::fs::read_dir(room.state())
            .unwrap()
            .map(|e| e.unwrap().path())
            .filter(|p| p.is_file())
            .map(|path| (path.clone(), std::fs::read(path).unwrap()))
            .collect::<std::collections::BTreeMap<_, _>>()
    };
    let before = state();
    assert!(!before.is_empty());
    let spy = Spy::new();
    let args = ["history", "event", id];
    let (status, answer) = room.json_with(&spy, "b", &args);
    assert_eq!(status, 0, "{answer}");
    assert_eq!(answer["target_event_id"], id);
    assert_eq!(answer["marked_read"], false);
    assert_eq!(answer["posts"].as_array().unwrap().len(), 3);
    assert_eq!(answer["posts"][0]["window_role"], "source");
    assert_eq!(answer["posts"][1]["window_role"], "reply_to_source");
    assert_eq!(answer["posts"][1]["parent"]["in_window"], true);
    assert_eq!(answer["posts"][2]["parent"]["in_window"], false);
    let calls = spy.seen.borrow();
    assert_eq!(calls.len(), 2);
    assert!(!calls[0].1);
    assert!(calls[1].1 && calls[1].0.contains("/events/window?"));
    let (status, text, _) = room.text("b", &args);
    assert_eq!(status, 0);
    assert!(text.contains("Requested source") && text.contains("Reply to the requested source"));
    for (who, event) in [("c", id), ("b", "event:missing")] {
        let miss = room.json(who, &["history", "event", event]);
        assert_eq!(miss["code"], "event_unavailable");
        assert!(miss.get("posts").is_none());
    }
    assert_eq!(state(), before);
}
