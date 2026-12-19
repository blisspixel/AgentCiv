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

/// Whether the Python host can verify signatures here: it needs the optional
/// `cryptography` package, and advertises `auth.signature` only with it.
fn python_verifies_signatures() -> bool {
    std::process::Command::new(common::python::interpreter())
        .args([
            "-c",
            "import cryptography.hazmat.primitives.asymmetric.ed25519",
        ])
        .output()
        .is_ok_and(|output| output.status.success())
}

#[test]
fn a_key_only_principal_signs_against_the_python_host_or_is_refused_without_a_fallback() {
    let keys = tempfile::TempDir::new().unwrap();
    let made = agentciv_board::signing::new_key(
        &keys.path().join("k.key.json"),
        Some("ed25519"),
        agentciv_board::time::now(),
    )
    .unwrap();
    agentciv_board::signing::new_key(
        &keys.path().join("w.key.json"),
        Some("ed25519"),
        agentciv_board::time::now(),
    )
    .unwrap();
    let room = Room::start_python_with(
        "members",
        &[
            json!({"principal": "agent:k", "token": null, "read": true, "write": true,
            "public_keys": [made["registration"]]}),
        ],
    );
    let path = |name: &str| keys.path().join(name).to_str().unwrap().to_owned();
    room.write_key_client("k", "agent:k", &path("k.key.json"), None);
    room.write_key_client("kw", "agent:k", &path("w.key.json"), None);
    let spy = Spy::new();
    let (_, welcome) = room.json_with(&spy, "k", &["welcome"]);
    let offered = welcome["connection"]["authentication"]["offered_by_board"] == true;
    assert_eq!(
        offered,
        python_verifies_signatures(),
        "the Python host offers signed requests exactly when it can verify them"
    );
    if !offered {
        // Without the optional package the host serves tokens only, and the key is never
        // traded for a token: nothing but discovery is sent.
        let spy = Spy::new();
        let (code, refused) = room.json_with(&spy, "k", &["new"]);
        assert_eq!(
            (code, refused["code"].as_str()),
            (1, Some("signing_not_offered"))
        );
        assert_eq!(spy.seen.borrow().len(), 1);
        return;
    }
    let posted = room.say("k", &["--all", "--text", "Signed for the Python host"]);
    assert_eq!(posted["outcome"], "recorded", "{posted}");
    assert!(texts(&room.json("a", &["new"])).contains(&"Signed for the Python host".to_owned()));
    let spy = Spy::new();
    let (code, read) = room.json_with(&spy, "k", &["new"]);
    assert_eq!(code, 0, "{read}");
    assert!(spy.seen.borrow().iter().all(|(_, token)| !token));

    // A lost acknowledgement: the retry is signed again with a new nonce and the host
    // returns the saved receipt, so one event is recorded.
    let arguments = ["post", "--all", "--text", "Signed once"];
    let preview = room.json("k", &arguments);
    let code = preview["confirm"].as_str().unwrap().to_owned();
    let mut confirmed = arguments.to_vec();
    confirmed.extend_from_slice(&["--confirm", &code]);
    let lossy = LostAnswers::new(1);
    let (status, recorded) = room.json_with(&lossy, "k", &confirmed);
    assert_eq!(
        (status, recorded["outcome"].as_str()),
        (0, Some("recorded")),
        "{recorded}"
    );
    assert_eq!(lossy.submits.get(), 2);
    assert_eq!(texts(&room.json("a", &["new"])), ["Signed once"]);

    let (code, refused) = room.json_with(&Spy::new(), "kw", &["new"]);
    assert_eq!(
        (code, refused["code"].as_str()),
        (1, Some("authentication_required"))
    );
}
