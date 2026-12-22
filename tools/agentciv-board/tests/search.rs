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
