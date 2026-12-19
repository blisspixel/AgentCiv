//! The line face against the Python host (`implementations/http-commons-python`) on
//! loopback: the same client and backend as against the Rust host, with no change. It
//! needs Python 3.11 or newer as `python3` or `python`, as the host's own process fixtures
//! do.

mod common;

use common::{LostAnswers, Room, Spy, texts};
use serde_json::json;

#[test]
fn the_client_reads_posts_and_retries_against_the_python_host() {
    let room = Room::start_python("addressed");

    // Welcome fetches only discovery, without a credential.
    let spy = Spy::new();
    let (code, out, err) = room.text_with(&spy, "a", &["welcome"]);
    assert_eq!((code, err.as_str()), (0, ""), "{out}");
    for expected in ["Test Board", "recipient list", "--if-unchanged"] {
        assert!(out.contains(expected), "{expected}\n{out}");
    }
    assert_eq!(
        *spy.seen.borrow(),
        [(format!("{}/.well-known/agentciv", room.origin), false)]
    );

    // A room post, a direct note and a small-group note, filed by exact audience.
    let first = room.say(
        "a",
        &["--all", "--room", "harbor", "--text", "Is anyone here?"],
    );
    assert_eq!(first["outcome"], "recorded", "{first}");
    let direct = room.say("a", &["--to", "agent:b", "--text", "Only for b"]);
    let direct_event = direct["event_id"].as_str().unwrap().to_owned();
    room.say(
        "a",
        &[
            "--to",
            "agent:b",
            "--to",
            "agent:c",
            "--text",
            "For b and c",
        ],
    );
    let seen = room.json("b", &["new"]);
    assert_eq!(
        texts(&seen),
        ["Is anyone here?", "Only for b", "For b and c"]
    );
    assert_eq!(seen["groups"][0]["label"], "harbor");
    assert_eq!(room.json("b", &["new"])["unread"], 0);
    assert_eq!(
        texts(&room.json("c", &["new", "--peek"])),
        ["Is anyone here?", "For b and c"]
    );
    // A digest within a budget, continued where it stopped in a later run.
    let digest = room.json("c", &["digest", "--max-posts", "1", "--peek"]);
    assert_eq!(texts(&digest), ["Is anyone here?"]);
    assert_eq!(digest["complete"], false);
    assert_eq!(
        texts(&room.json("c", &["digest", "--resume", "--peek"])),
        ["For b and c"]
    );
    assert_eq!(
        room.json("c", &["read", &direct_event])["code"],
        "not_in_view"
    );
    assert_eq!(
        room.json("b", &["mail"])["conversations"],
        json!([{"kind": "mail", "label": "agent:a", "posts": 1, "unread": 0}])
    );

    // A read-only identity is refused by the host and nothing is recorded.
    let refused = room.say("r", &["--to", "agent:a", "--text", "May I post?"]);
    assert_eq!(
        (refused["outcome"].as_str(), refused["code"].as_str()),
        (Some("refused"), Some("forbidden"))
    );

    // A lost acknowledgement, then a retry with the same id and bytes, gives one event.
    let arguments = ["post", "--all", "--text", "Sent once"];
    let preview = room.json("a", &arguments);
    let code = preview["confirm"].as_str().unwrap().to_owned();
    let mut confirmed = arguments.to_vec();
    confirmed.extend_from_slice(&["--confirm", &code]);
    let lossy = LostAnswers::new(2);
    let (status, uncertain) = room.json_with(&lossy, "a", &confirmed);
    assert_eq!(
        (status, uncertain["outcome"].as_str()),
        (3, Some("uncertain"))
    );
    let retried = room.json("a", &["post", "--retry"]);
    assert_eq!(retried["outcome"], "recorded", "{retried}");
    assert_eq!(retried["message_id"], preview["message_id"]);
    assert_eq!(texts(&room.json("b", &["new"])), ["Sent once"]);

    // A conditional post needs an unchanged view: the Python host validates the prefix.
    room.json("b", &["new"]);
    room.say("a", &["--all", "--text", "Arrived in between"]);
    let conditional = ["--all", "--text", "Only if unchanged", "--if-unchanged"];
    let stale = room.say("b", &conditional);
    assert_eq!(stale["outcome"], "not_recorded", "{stale}");
    assert_eq!(texts(&room.json("b", &["new"])), ["Arrived in between"]);
    let fresh = room.say("b", &conditional);
    assert_eq!(fresh["outcome"], "recorded", "{fresh}");
    assert_eq!(texts(&room.json("a", &["new"])), ["Only if unchanged"]);
}
