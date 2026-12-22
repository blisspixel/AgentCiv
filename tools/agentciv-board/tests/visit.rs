//! One-time reads have no dependency on the saved mailbox, even on failure.
mod common;

use agentciv_board::client::{ClientFile, load_client};
use agentciv_board::http::{Method, Wire, WireError};
use agentciv_board::visit::{Audience, Failure, MAX_PAGES, Visit};
use common::{
    LostAnswers, ORIGIN, Room, SCRIPT_TOKEN, Script, Spy, WORLD, discovery, event, page, world,
};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

fn snapshot(path: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    std::fs::read_dir(path)
        .unwrap()
        .map(|entry| {
            let path = entry.unwrap().path();
            let bytes = std::fs::read(&path).unwrap();
            (path, bytes)
        })
        .collect()
}

fn saved_and_temporary(room: Room) {
    let grant = || load_client(&room.directory.path().join("client-a.json")).unwrap();
    let wire = Spy::new();
    let start = || Visit::open(&room.origin, WORLD, grant(), &wire).unwrap();
    std::fs::create_dir_all(room.state()).unwrap();
    let empty = snapshot(&room.state());
    assert!(empty.is_empty());
    let mut visit = start();
    assert_eq!(wire.seen.borrow().len(), 1);
    assert!(!wire.seen.borrow()[0].1);
    assert!(!visit.receipt().reached_end);
    assert!(visit.next_page().unwrap().unwrap().is_empty());
    assert!(visit.receipt().reached_end);
    assert!(visit.next_page().unwrap().is_none());
    drop(visit);
    assert_eq!(snapshot(&room.state()), empty);

    let hostile = "One \u{1b}[31mred\u{1b}[0m leaf\u{202e}.";
    room.raw_submit(
        "b",
        "one",
        &["agent:a", "agent:b", "agent:c"],
        json!({"text":hostile,"topic":"forest"}),
    );
    room.raw_submit(
        "c",
        "two",
        &["agent:c", "agent:a"],
        json!({"text":"A question"}),
    );
    room.raw_submit(
        "b",
        "three",
        &["agent:r", "agent:b", "agent:a"],
        json!({"text":"Group"}),
    );
    room.raw_submit(
        "c",
        "four",
        &["agent:c", "agent:b"],
        json!({"text":"Someone else"}),
    );

    let mut visit = start();
    assert!(visit.roster().is_some());
    let entries = visit.next_page().unwrap().unwrap();
    assert_eq!(
        entries.iter().map(|e| e.audience).collect::<Vec<_>>(),
        [
            Audience::AllListed,
            Audience::Direct,
            Audience::Group,
            Audience::NotAddressed
        ]
    );
    let first = &entries[0];
    assert_eq!(first.record.author, "agent:b");
    assert_eq!(first.record.text.as_deref(), Some(hostile));
    assert_eq!(first.record.to, ["agent:a", "agent:b", "agent:c"]);
    let display = first.display_text().unwrap();
    assert_eq!((display.sequences_removed, display.bidi_shown), (2, 1));
    assert!(!display.text.contains('\u{1b}'));
    assert_eq!(entries[1].record.message_id.as_deref(), Some("two"));
    assert_eq!(snapshot(&room.state()), empty);

    let normal = room.json("a", &["new"]);
    assert_eq!(normal["unread"], 4);
    assert_eq!(room.json("a", &["new", "--peek"])["unread"], 0);
    let args = ["post", "--all", "--text", "An uncertain outcome"];
    let preview = room.json("a", &args);
    let mut send = args.to_vec();
    send.extend(["--confirm", preview["confirm"].as_str().unwrap()]);
    let (status, _) = room.json_with(&LostAnswers::new(2), "a", &send);
    assert_eq!(status, 3);
    let before = snapshot(&room.state());
    assert!(!before.is_empty());
    let mut refused = grant();
    refused.token = "refused-grant".to_owned();
    let mut denied = Visit::open(&room.origin, WORLD, refused, &wire).unwrap();
    assert!(matches!(denied.next_page(), Err(Failure::Authentication)));
    assert_eq!(denied.receipt().pages, 0);
    let mut again = start();
    let current = again.next_page().unwrap().unwrap();
    assert_eq!(current[0].record.event_id, first.record.event_id);
    assert_eq!(current.len(), 5);
    assert_eq!(snapshot(&room.state()), before);
    // No state write, no outbox reconciliation. The ordinary client resumes it.
    assert_eq!(room.json("a", &args)["message_id"], preview["message_id"]);
    assert_eq!(room.json("a", &["post", "--retry"])["outcome"], "recorded");
    assert_eq!(room.json("a", &["new", "--peek"])["unread"], 0);
    let requests = wire.seen.borrow();
    assert_eq!(requests.len(), 8);
    for pair in requests.as_chunks::<2>().0 {
        assert!(pair[0].0.ends_with("/.well-known/agentciv") && !pair[0].1);
        assert!(pair[1].0.starts_with(&format!("{}/events", room.origin)) && pair[1].1);
    }
}

#[test]
fn rust_host_normal_and_temporary_sessions_are_independent() {
    saved_and_temporary(Room::start("members"));
}

#[test]
fn python_host_normal_and_temporary_sessions_are_independent() {
    saved_and_temporary(Room::start_python("members"));
}

fn grant() -> ClientFile {
    ClientFile {
        origin: ORIGIN.into(),
        world: "civ:script".into(),
        principal: "agent:me".into(),
        token: SCRIPT_TOKEN.into(),
        ..ClientFile::default()
    }
}

fn msg(seq: i64) -> Value {
    let mut entry = event(seq, "agent:you", "untrusted words");
    let message = &mut entry["body"]["message"];
    message["type"] = json!("message");
    message["protocol_version"] = json!("0.1-draft");
    message["world"] = json!("civ:script");
    entry["protocol_version"] = json!("0.1-draft");
    entry
}

struct Reads(Script);
impl Wire for Reads {
    fn request(
        &self,
        method: Method,
        url: &str,
        token: Option<&str>,
        body: Option<&[u8]>,
        headers: &[(&str, &str)],
    ) -> Result<(u16, Vec<u8>), WireError> {
        assert_eq!(method, Method::Get);
        assert!(body.is_none());
        if self.0.urls.borrow().is_empty() {
            assert_eq!(url, format!("{ORIGIN}/.well-known/agentciv"));
            assert!(token.is_none());
        } else {
            assert_eq!(token, Some(SCRIPT_TOKEN));
            assert!(url.starts_with(&format!("{ORIGIN}/events")));
        }
        self.0.request(method, url, token, body, headers)
    }
}

fn open(wire: &Reads) -> Visit<'_> {
    Visit::open(ORIGIN, "civ:script", grant(), wire).unwrap()
}

#[test]
fn pages_have_exact_ids_and_receipts_have_no_peer_text_or_cursor() {
    let mut group = msg(7);
    group["body"]["message"]["to"] = json!(["agent:me", "agent:you", "agent:third"]);
    let mut other = msg(10);
    other["kind"] = json!("event.redacted");
    other["body"] = json!({});
    let wire = Reads(Script::new(vec![
        world(),
        Ok((200, page(json!([msg(1), group]), "opaque & cursor", true))),
        Ok((200, page(json!([other]), "opaque-end", false))),
    ]));
    let mut visit = open(&wire);
    assert!(visit.roster().is_none());
    let first = visit.next_page().unwrap().unwrap();
    assert_eq!(first[0].record.event_id, "event:1");
    assert_eq!(first[0].audience, Audience::Direct);
    assert_eq!(first[1].audience, Audience::Group);
    assert!(!visit.receipt().reached_end);
    assert_eq!(wire.0.urls.borrow().len(), 2);
    let last = visit.next_page().unwrap().unwrap();
    assert_eq!(last[0].audience, Audience::OtherRecord);
    assert!(last[0].display_text().is_none());
    assert_eq!(
        wire.0.urls.borrow()[2],
        format!("{ORIGIN}/events?after=opaque+%26+cursor")
    );
    assert_eq!(
        serde_json::to_value(visit.receipt()).unwrap(),
        json!({"events":3,"pages":2,"reached_end":true,"failure":null})
    );
}

#[test]
fn wrong_board_and_bad_grant_stop_before_transport() {
    let wire = Reads(Script::new(vec![]));
    let expected = |client| Visit::open(ORIGIN, "civ:script", client, &wire).err();
    let mut wrong = grant();
    wrong.world = "different".to_owned();
    assert_eq!(expected(wrong), Some(Failure::Binding));
    for origin in [
        "https://other.example",
        "http://board.example",
        "https://board.example/path",
    ] {
        assert!(matches!(
            Visit::open(origin, "civ:script", grant(), &wire),
            Err(Failure::Binding)
        ));
    }
    let mut invalid = grant();
    invalid.token.clear();
    assert_eq!(expected(invalid), Some(Failure::Authentication));
    assert!(wire.0.urls.borrow().is_empty());
    for answer in [
        discovery().replace("civ:script", "civ:other"),
        discovery().replace(ORIGIN, "https://elsewhere.example"),
    ] {
        let blocked = Reads(Script::new(vec![Ok((200, answer))]));
        assert!(matches!(
            Visit::open(ORIGIN, "civ:script", grant(), &blocked),
            Err(Failure::Binding)
        ));
        assert_eq!(blocked.0.urls.borrow().len(), 1);
    }
}

#[test]
fn failure_after_a_page_is_terminal_and_diagnostics_are_closed() {
    for (status, problem, expected) in [
        (401, "not_allowed", Failure::Authentication),
        (403, "secret_host_code", Failure::Forbidden),
        (429, "secret_host_code", Failure::RateLimited),
        (429, "cursor_capacity", Failure::CursorCapacity),
        (410, "cursor_expired", Failure::PositionLost),
        (503, "secret_host_code", Failure::ReadFailed),
    ] {
        let wire = Reads(Script::new(vec![
            world(),
            Ok((200, page(json!([msg(1)]), "opaque", true))),
            Ok((
                status,
                json!({"code":problem,"detail":SCRIPT_TOKEN}).to_string(),
            )),
        ]));
        let mut visit = open(&wire);
        assert_eq!(visit.next_page().unwrap().unwrap().len(), 1);
        for _ in 0..2 {
            assert!(matches!(visit.next_page(), Err(error) if error==expected));
        }
        assert_eq!(wire.0.urls.borrow().len(), 3);
        assert_eq!(
            serde_json::to_value(visit.receipt()).unwrap(),
            json!({"events":1,"pages":1,"reached_end":false,"failure":expected})
        );
    }
    let wire = Reads(Script::new(vec![world(), Err(WireError::Uncertain)]));
    assert!(matches!(open(&wire).next_page(), Err(Failure::Transport)));
}

#[test]
fn broken_pages_never_yield_partial_entries_or_a_false_end() {
    let valid = msg(1);
    let bad = |second| page(json!([valid, second]), "next", false);
    let mut samples = vec![
        bad(msg(1)),
        bad(msg(0)),
        bad(msg(2)).replace("event:2", "event:1"),
        bad(msg(2)).replace("untrusted words", SCRIPT_TOKEN),
        bad(msg(2)).replace("false", "null"),
        page(json!([]), SCRIPT_TOKEN, true),
    ];
    for (path, replacement) in [
        ("/body/message/to", json!(["agent:me", true])),
        ("/body/message/to", json!(["agent:me", "agent:me"])),
        ("/body/message/to", Value::Null),
        ("/body/message/world", json!("another-world")),
        ("/actor", json!("agent:other")),
        ("/sequence", json!(-1)),
        ("/id", json!(SCRIPT_TOKEN)),
    ] {
        let mut entry = msg(2);
        *entry.pointer_mut(path).unwrap() = replacement;
        samples.push(bad(entry));
    }
    for sample in samples {
        let wire = Reads(Script::new(vec![world(), Ok((200, sample))]));
        let mut visit = open(&wire);
        assert!(matches!(visit.next_page(), Err(Failure::InvalidPage)));
        assert_eq!(visit.receipt().pages, 0);
        assert!(!visit.receipt().reached_end);
    }
}

#[test]
fn loops_and_visit_limits_stop_before_an_extra_fetch() {
    let wire = Reads(Script::new(vec![
        world(),
        Ok((200, page(json!([msg(1)]), "opaque", true))),
        Ok((200, page(json!([msg(3)]), "opaque", true))),
    ]));
    let mut visit = open(&wire);
    visit.next_page().unwrap();
    assert!(matches!(visit.next_page(), Err(Failure::InvalidPage)));
    let mut answers = vec![world()];
    for n in 1..=MAX_PAGES {
        answers.push(Ok((
            200,
            page(json!([msg(n as i64)]), &format!("cursor-{n}"), true),
        )));
    }
    let wire = Reads(Script::new(answers));
    let mut visit = open(&wire);
    for _ in 0..MAX_PAGES {
        visit.next_page().unwrap();
    }
    assert!(matches!(visit.next_page(), Err(Failure::Limit)));
    assert_eq!(wire.0.urls.borrow().len(), 1 + MAX_PAGES);
    assert!(!visit.receipt().reached_end);
    let wire = Reads(Script::new(vec![
        world(),
        Ok((200, page(json!([]), &"x".repeat(2049), true))),
    ]));
    assert!(matches!(open(&wire).next_page(), Err(Failure::Limit)));
}

#[test]
fn an_oversized_page_stops_without_treating_it_as_an_empty_view() {
    let oversized = vec![Value::Null; agentciv_board::visit::MAX_EVENTS + 1];
    let wire = Reads(Script::new(vec![
        world(),
        Ok((200, page(json!(oversized), "final", false))),
    ]));
    let mut visit = open(&wire);
    assert!(matches!(visit.next_page(), Err(Failure::Limit)));
    assert!(!visit.receipt().reached_end);
    assert_eq!(visit.receipt().events, 0);
}
