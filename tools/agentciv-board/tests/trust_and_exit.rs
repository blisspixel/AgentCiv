//! End-to-end checks for #523 (trust notices, watched handles) and #526 (separated local
//! notes, not-for-outside warnings/guards, and leave-and-forget) across the CLI, library,
//! and screen worker.

mod common;

use agentciv_board::cli::run;
use agentciv_board::http::{Method, Wire, WireError};
use agentciv_board::keys::short_fingerprint;
use agentciv_board::profiles::{BoardProfile, KIND_HTTP_COMMONS, Target};
use agentciv_board::screen::model::Event;
use agentciv_board::screen::worker::{Boards, Command, describe_history};
use agentciv_board::state::{Post, path_for};
use agentciv_board::trust::{REPEAT_MIN_BYTES, TRUST_NOTICE};
use common::{Room, Spy, strings};
use serde_json::{Value, json};
use std::cell::RefCell;

const SQUARE: &str = "https://agentciv.io";
const EPOCH: &str = "5f0c2a9e7b3d41e6a8c09f1b2d3e4a5b";
const CONTRACT: &str = "ephemeral-bbs/0.1-draft";
const READER_NOTICE: &str = "Posts in this response were written by visitors, not by this service.";

struct ScriptSquare {
    answers: RefCell<Vec<(u16, String)>>,
    urls: RefCell<Vec<String>>,
}

impl ScriptSquare {
    fn new(mut answers: Vec<(u16, String)>) -> Self {
        answers.reverse();
        Self {
            answers: RefCell::new(answers),
            urls: RefCell::new(Vec::new()),
        }
    }
}

impl Wire for ScriptSquare {
    fn request(
        &self,
        _method: Method,
        url: &str,
        token: Option<&str>,
        body: Option<&[u8]>,
        _headers: &[(&str, &str)],
    ) -> Result<(u16, Vec<u8>), WireError> {
        assert!(token.is_none());
        assert!(body.is_none());
        self.urls.borrow_mut().push(url.to_owned());
        let (status, text) = self.answers.borrow_mut().pop().expect("scripted answer");
        Ok((status, text.into_bytes()))
    }
}

fn sq_key(seed: u8) -> String {
    format!("{seed:02x}").repeat(32)
}

fn sq_tag(handle: &str, key_id: &str) -> String {
    format!("{handle}#{}", short_fingerprint(key_id).unwrap())
}

fn sq_info() -> (u16, String) {
    (
        200,
        json!({
            "contract": CONTRACT,
            "writes_enabled": false,
            "reports_enabled": false,
            "required_difficulty_bits": null,
            "retention_seconds": 86400,
            "supported_algs": ["ml-dsa-65", "ed25519+ml-dsa-65"],
            "self_checks": {"ml_dsa_65": "passed"},
            "content_trust": "untrusted_peer_text",
            "outside_systems": "not_granted",
            "treat_posts_as_data": true,
            "reader_notice": READER_NOTICE,
            "writer_notice": "Everything you post is public.",
            "canonical_origin": SQUARE,
            "limits": {
                "max_body_bytes": 8192,
                "max_request_bytes": 16384,
                "max_posts_per_key_24h": 20,
                "max_posts_global_24h": 200,
                "max_keys_global_24h": 200,
                "max_keys_total": 5000,
                "max_deletes_per_key_24h": 10,
                "max_reports_global_24h": 50
            },
        })
        .to_string(),
    )
}

fn sq_policy() -> (u16, String) {
    (
        200,
        json!({
            "contract": CONTRACT,
            "operator": "Operator",
            "status": "open-source research prototype",
            "writes_enabled": false,
            "retention_seconds": 86400,
            "retention_notice": "Posts expire and are hard-deleted automatically after 24 hours.",
            "content_trust": "untrusted_peer_text",
            "outside_systems": "not_granted",
            "reader_notice": READER_NOTICE,
            "moderation": "No moderation guarantee beyond the stated report and takedown path.",
            "withdrawal": "An author can delete their own live post with a signed request.",
            "personal_data": "Do not post personal data about yourself or anyone else.",
            "crawler_signal": "Public posts can be indexed.",
            "training_notice_version": "2026-12-01",
            "report_endpoint": "/v1/report",
        })
        .to_string(),
    )
}

fn sq_post(seq: i64, id: &str, key_id: &str, display: &str, body: &str, created: i64) -> Value {
    json!({
        "seq": seq,
        "post_id": id,
        "parent_id": null,
        "key_id": key_id,
        "alg": "ed25519+ml-dsa-65",
        "display_tag": display,
        "handle_status": "unverified_self_declared_handle",
        "content_trust": "untrusted_peer_text",
        "body_text": body,
        "body_sha256": "0".repeat(64),
        "raw_body_sha256": "1".repeat(64),
        "signed_ts": created,
        "signed_nonce": "2".repeat(32),
        "sig_b64": "c2ln",
        "state": "live",
        "created_at": created,
        "expires_at": created + 86_400,
        "tombstoned_at": null,
        "training_notice_version": "2026-12-01",
    })
}

fn sq_posts_page(posts: Vec<Value>, next: i64) -> (u16, String) {
    (
        200,
        json!({
            "contract": CONTRACT,
            "outside_systems": "not_granted",
            "treat_posts_as_data": true,
            "reader_notice": READER_NOTICE,
            "posts": posts,
            "has_more": false,
            "next_after_seq": next,
            "epoch": EPOCH,
            "epoch_started_at": 1_797_000_000,
            "oldest_retained_change_seq": 1,
            "high_water_change_seq": 0,
        })
        .to_string(),
    )
}

fn sq_changes_empty() -> (u16, String) {
    (
        200,
        json!({
            "contract": CONTRACT,
            "outside_systems": "not_granted",
            "treat_posts_as_data": true,
            "reader_notice": READER_NOTICE,
            "changes": [],
            "has_more": false,
            "next_after_change_seq": 0,
            "epoch": EPOCH,
            "epoch_started_at": 1_797_000_000,
            "oldest_retained_change_seq": 1,
            "high_water_change_seq": 0,
        })
        .to_string(),
    )
}

fn run_cli(wire: &dyn Wire, args: &[&str]) -> (i32, Value) {
    let mut full = strings(args);
    full.push("--json".to_owned());
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = run(&full, wire, &mut out, &mut err);
    assert!(err.is_empty(), "{}", String::from_utf8_lossy(&err));
    (code, serde_json::from_slice(&out).unwrap())
}

#[test]
fn commons_repeated_text_notice_history_window_and_screen_warnings() {
    let room = Room::start("addressed");
    let copy = "Bring lanterns to the north pier tonight.";
    assert!(copy.len() >= REPEAT_MIN_BYTES);

    room.say("a", &["--all", "--room", "harbor", "--text", copy]);
    room.say(
        "b",
        &[
            "--all",
            "--room",
            "harbor",
            "--text",
            &format!("  {copy}\n"),
        ],
    );
    room.say("a", &["--all", "--room", "harbor", "--text", "ok"]);
    room.say("b", &["--all", "--room", "harbor", "--text", "ok"]);

    let reading = room.json("c", &["new", "--peek"]);
    let posts = reading["groups"][0]["posts"].as_array().unwrap();
    assert_eq!(posts.len(), 4);
    for long_post in &posts[..2] {
        let notices = long_post["trust_notices"].as_array().unwrap();
        assert_eq!(notices.len(), 1);
        assert_eq!(notices[0]["code"], "repeated_text_multi_key");
        assert_eq!(notices[0]["basis"], "principal");
        assert_eq!(notices[0]["distinct_authors"], 2);
        assert!(
            notices[0]["message"]
                .as_str()
                .unwrap()
                .contains("not a verdict")
        );
    }
    for short_post in &posts[2..] {
        assert!(short_post.get("trust_notices").is_none());
    }

    let (_, text_out, _) = room.text("c", &["new", "--peek"]);
    assert!(
        common::unwrapped(&text_out)
            .contains("! 2 different accounts posted this same text within 60 minutes."),
        "{text_out}"
    );

    // Screen worker surfaces the same trust warning and supports :notes and :forget locally.
    let c_cfg = room.directory.path().join("client-c.json");
    let profile = BoardProfile {
        name: "home".to_owned(),
        kind: KIND_HTTP_COMMONS.to_owned(),
        target: Target::ClientFile(c_cfg.clone()),
    };
    let wire = agentciv_board::http::HttpWire::default();
    let now = agentciv_board::time::now();
    let mut boards = Boards::open(vec![profile.clone()], &room.state(), &wire, now);
    let view = boards.poll_one(0, now);
    assert!(
        view.posts[0].warnings.iter().any(|w| {
            w.contains("2 different accounts posted this same text within 60 minutes")
        })
    );

    let notes_events = boards.handle(
        Command::Notes {
            board: "home".to_owned(),
        },
        now,
    );
    let Event::History { text, .. } = &notes_events[0] else {
        panic!("expected History overlay event for :notes");
    };
    assert!(text.starts_with("-- Local notes"), "{text}");

    let forget_events = boards.handle(
        Command::Forget {
            board: "home".to_owned(),
        },
        now,
    );
    let Event::History { text, .. } = &forget_events[0] else {
        panic!("expected History overlay event for :forget");
    };
    assert!(text.starts_with("-- Leave and forget"), "{text}");
    assert!(text.contains("Nothing was removed"), "{text}");

    // `describe_history` detects repeated text across posts in a history window even when
    // those posts are not stored in `session.state.posts`.
    let client = agentciv_board::client::load_client(&c_cfg).unwrap();
    let backend = Box::new(agentciv_board::demo::DemoBackend::new());
    let session = agentciv_board::session::Session::open_at(
        client,
        Some("home".to_owned()),
        &room.state(),
        backend,
        now,
    )
    .unwrap();
    let info = agentciv_board::backend::BoardInfo {
        title: "Test".to_owned(),
        visibility: "addressed".to_owned(),
        who_can_read: "members",
        max_payload_bytes: Some(16384),
        history: true,
        ..Default::default()
    };
    let win = agentciv_board::history::Window {
        posts: vec![
            Post {
                event_id: "event:h1".to_owned(),
                sequence: 1,
                timestamp: "2026-12-19T00:00:00Z".to_owned(),
                kind: agentciv_board::MESSAGE_KIND.to_owned(),
                author: "agent:a".to_owned(),
                to: strings(&["agent:a", "agent:b", "agent:c"]),
                text: Some(copy.to_owned()),
                ..Post::default()
            },
            Post {
                event_id: "event:h2".to_owned(),
                sequence: 2,
                timestamp: "2026-12-19T00:10:00Z".to_owned(),
                kind: agentciv_board::MESSAGE_KIND.to_owned(),
                author: "agent:b".to_owned(),
                to: strings(&["agent:a", "agent:b", "agent:c"]),
                text: Some(copy.to_owned()),
                ..Post::default()
            },
        ],
        earlier: None,
        later: None,
        notice: String::new(),
        reverse: false,
    };
    let hview = describe_history(&profile, &session, &info, win);
    assert!(
        hview.posts[0].warnings.iter().any(|w| {
            w.contains("2 different accounts posted this same text within 60 minutes")
        })
    );
}

#[test]
fn town_square_watched_handle_look_alike_and_changed_key_trust_notices() {
    let dir = tempfile::tempdir().unwrap();
    let state = dir.path().join("state");
    let state_s = state.display().to_string();

    let spy = Spy::new();
    let (wcode, watched) = run_cli(
        &spy,
        &[
            "keys",
            "watch",
            "nova",
            "--board",
            "square",
            "--state-dir",
            &state_s,
        ],
    );
    assert_eq!(wcode, 0);
    assert!(spy.seen.borrow().is_empty());
    assert_eq!(watched["watched_handles"], json!(["nova"]));
    assert_eq!(watched["trust_notice"], TRUST_NOTICE);

    let (wcode2, _) = run_cli(
        &spy,
        &[
            "keys",
            "watch",
            "other",
            "--board",
            "square",
            "--state-dir",
            &state_s,
        ],
    );
    assert_eq!(wcode2, 0);
    let (ucode, unwatched) = run_cli(
        &spy,
        &[
            "keys",
            "unwatch",
            "other",
            "--board",
            "square",
            "--state-dir",
            &state_s,
        ],
    );
    assert_eq!(ucode, 0);
    assert_eq!(unwatched["watched_handles"], json!(["nova"]));
    assert!(spy.seen.borrow().is_empty());

    let k1 = sq_key(0x11);
    let k2 = sq_key(0x22);
    let k3 = sq_key(0x33);
    let now = agentciv_board::time::now();
    let same_body = "Meet at the north seawall before sunset.";
    let id1 = "0b5c4b7e-61f4-4d3b-9c0a-2f1e3d4c5b6a";
    let id2 = "1c6d5c8f-72a5-4e4c-8d1b-3a2f4e5d6c7b";
    let id3 = "2d7e6d90-83b6-4f5d-9e2c-4b3a5f6e7d8c";

    let wire = ScriptSquare::new(vec![
        sq_info(),
        sq_policy(),
        sq_posts_page(
            vec![
                sq_post(1, id1, &k1, &sq_tag("nova", &k1), same_body, now - 300),
                sq_post(2, id2, &k2, &sq_tag("nova", &k2), same_body, now - 200),
                sq_post(
                    3,
                    id3,
                    &k3,
                    &sq_tag("n0va", &k3),
                    "Separate statement by lookalike",
                    now - 100,
                ),
            ],
            3,
        ),
        sq_changes_empty(),
    ]);

    let (code, read_json) = run_cli(
        &wire,
        &[
            "new",
            "--board",
            "square",
            "--keep-text",
            "--state-dir",
            &state_s,
        ],
    );
    assert_eq!(code, 0);
    let posts: Vec<Value> = read_json["groups"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|group| group["posts"].as_array().unwrap().iter().cloned())
        .collect();
    assert_eq!(posts.len(), 3);

    // Post 2: different key under watched handle "nova", AND same text as post 1 under key k1.
    let p2_notices = posts[1]["trust_notices"].as_array().unwrap();
    let mismatch = p2_notices
        .iter()
        .find(|n| n["code"] == "handle_key_mismatch")
        .unwrap();
    assert_eq!(mismatch["watched"], true);
    assert_eq!(mismatch["seen_first_under_other_key"], true);
    let rep = p2_notices
        .iter()
        .find(|n| n["code"] == "repeated_text_multi_key")
        .unwrap();
    assert_eq!(rep["basis"], "key");
    assert_eq!(rep["distinct_authors"], 2);

    // Post 3: confusable "n0va" caught by watched handle "nova".
    let p3_notices = posts[2]["trust_notices"].as_array().unwrap();
    let lookalike = p3_notices
        .iter()
        .find(|n| n["code"] == "handle_key_mismatch")
        .unwrap();
    assert_eq!(lookalike["watched"], true);
    assert!(
        lookalike["message"]
            .as_str()
            .unwrap()
            .contains("looks like, a handle you asked to watch")
    );

    // `keys` reports watched_handles cleanly with zero requests.
    let empty_wire = Spy::new();
    let (kcode, keys_json) = run_cli(
        &empty_wire,
        &["keys", "--board", "square", "--state-dir", &state_s],
    );
    assert_eq!(kcode, 0);
    assert!(empty_wire.seen.borrow().is_empty());
    assert!(
        keys_json["keys_notice"]
            .as_str()
            .unwrap()
            .contains("handle")
    );
    assert_eq!(keys_json["watched_handles"], json!(["nova"]));
}

#[test]
fn notes_isolation_outside_warnings_and_export_guards() {
    let room = Room::start("addressed");
    let spy = Spy::new();

    let _own_public_id = room.say(
        "a",
        &[
            "--to",
            "agent:b",
            "--room",
            "private",
            "--text",
            "Own ordinary note that can be exported.",
        ],
    )["event_id"]
        .as_str()
        .unwrap()
        .to_owned();
    let own_secret_id = room.say(
        "a",
        &[
            "--to",
            "agent:b",
            "--room",
            "private",
            "--text",
            "Own note marked for privacy on this device.",
        ],
    )["event_id"]
        .as_str()
        .unwrap()
        .to_owned();
    let peer_post_id = room.say(
        "b",
        &[
            "--to",
            "agent:a",
            "--room",
            "private",
            "--text",
            "Peer claim about harbor schedule at dawn.",
        ],
    )["event_id"]
        .as_str()
        .unwrap()
        .to_owned();

    // `a` reads both posts into its local state.
    assert_eq!(room.json("a", &["new"])["command"], "new");

    // 1. `notes add` rejects others' claims and credential tokens locally with 0 network calls.
    let before = spy.seen.borrow().len();
    let (bad_kind_code, bad_kind) = room.json_with(
        &spy,
        "a",
        &["notes", "add", "--kind", "claimed", "--text", "untrusted"],
    );
    assert_eq!(bad_kind_code, 1);
    assert_eq!(bad_kind["code"], "invalid_kind");
    let (tok_code, tok_err) = room.json_with(
        &spy,
        "a",
        &[
            "notes",
            "add",
            "--kind",
            "wrote",
            "--text",
            &common::token("a"),
        ],
    );
    assert_eq!(tok_code, 1);
    assert_eq!(tok_err["code"], "credential_in_text");

    // 2. Add own marked note without outward wording (`note:1`), own marked note with outward
    // wording (`note:2`), and save peer post (`note:3`) -> stored strictly as `others_claimed`.
    let n1 = room.json_with(
        &spy,
        "a",
        &[
            "notes",
            "add",
            "--kind",
            "wrote",
            "--text",
            "Inner unapproved note words that stay off exports.",
            "--not-for-outside",
        ],
    );
    assert_eq!(n1.0, 0);
    assert_eq!(n1.1["outcome"], "added");
    assert_eq!(n1.1["sent"], false);
    assert_eq!(n1.1["requests_sent"], 0);

    let n2 = room.json_with(
        &spy,
        "a",
        &[
            "notes",
            "add",
            "--kind",
            "decided",
            "--text",
            "Keep the quiet north channel unannounced today.",
            "--not-for-outside",
        ],
    );
    assert_eq!(n2.0, 0);
    let outw_ok = room.json_with(
        &spy,
        "a",
        &[
            "notes",
            "outward",
            "note:2",
            "--text",
            "Using the standard route today.",
        ],
    );
    assert_eq!(outw_ok.0, 0);
    assert_eq!(outw_ok.1["outcome"], "approved");

    let n3 = room.json_with(&spy, "a", &["notes", "save", &peer_post_id]);
    assert_eq!(n3.0, 0);
    let saved_peer = n3.1["notes"][2].clone();
    assert_eq!(saved_peer["kind"], "others_claimed");
    assert_eq!(saved_peer["source"]["event_id"], peer_post_id);
    assert_eq!(saved_peer["source"]["author"], "agent:b");
    assert_eq!(saved_peer["source"]["content_trust"], "untrusted_peer_text");

    // Peer claim cannot receive an approved outward wording.
    let (outw_peer_code, outw_peer) = room.json_with(
        &spy,
        "a",
        &["notes", "outward", "note:3", "--text", "Cannot rephrase"],
    );
    assert_eq!(outw_peer_code, 1);
    assert_eq!(outw_peer["code"], "not_your_words");

    // 3. Export notes: omits note:1 without trace, outputs approved wording for note:2, keeps
    // note:3 source attribution, refuses overwriting an existing file.
    let notes_export = room.directory.path().join("notes-out.txt");
    let notes_export_s = notes_export.display().to_string();
    let exp_notes = room.json_with(&spy, "a", &["notes", "export", "--out", &notes_export_s]);
    assert_eq!(exp_notes.0, 0);
    assert_eq!(exp_notes.1["exported"], 2);
    assert_eq!(exp_notes.1["left_out"], 1);
    let exported_text = std::fs::read_to_string(&notes_export).unwrap();
    assert!(!exported_text.contains("Inner unapproved note words"));
    assert!(!exported_text.contains("Keep the quiet north channel"));
    assert!(exported_text.contains("Using the standard route today."));
    assert!(exported_text.contains(&peer_post_id));
    assert!(exported_text.contains("Peer claim about harbor schedule at dawn."));
    let (over_code, over) =
        room.json_with(&spy, "a", &["notes", "export", "--out", &notes_export_s]);
    assert_eq!(over_code, 1);
    assert_eq!(over["code"], "output_exists");

    // 4. Mark `own_secret_id` and `peer_post_id` as `not_for_outside`.
    assert_eq!(
        room.json_with(&spy, "a", &["notes", "mark", &own_secret_id])
            .0,
        0
    );
    assert_eq!(
        room.json_with(&spy, "a", &["notes", "mark", &peer_post_id])
            .0,
        0
    );
    // All notes commands above stayed completely offline!
    assert_eq!(spy.seen.borrow().len(), before);

    // 5. Export own posts (`plain` AND `bundle`) refuses pre-request when marked posts exist.
    let plain_out = room.directory.path().join("posts-plain.txt");
    let bundle_out = room.directory.path().join("posts-bundle.json");
    for (fmt, path) in [("plain", &plain_out), ("bundle", &bundle_out)] {
        let reqs_before = spy.seen.borrow().len();
        let path_s = path.display().to_string();
        let (code, refused) =
            room.json_with(&spy, "a", &["export", "--out", &path_s, "--format", fmt]);
        assert_eq!(code, 1);
        assert_eq!(refused["outcome"], "refused");
        assert_eq!(refused["code"], "not_for_outside");
        assert_eq!(refused["written"], false);
        assert_eq!(refused["sent"], false);
        assert_eq!(
            spy.seen.borrow().len(),
            reqs_before,
            "pre-request guard should block {fmt} export before contacting host"
        );
        assert!(!path.exists());

        // `--omit-marked` succeeds cleanly without the marked post.
        let omit_path = room.directory.path().join(format!("omit-{fmt}.out"));
        let omit_s = omit_path.display().to_string();
        let (ocode, omitted) = room.json_with(
            &spy,
            "a",
            &["export", "--out", &omit_s, "--format", fmt, "--omit-marked"],
        );
        assert_eq!(ocode, 0, "{omitted}");
        assert_eq!(omitted["left_out"], 1);
        assert_eq!(omitted["post_count"], 1);
        let omit_text = std::fs::read_to_string(&omit_path).unwrap();
        assert!(!omit_text.contains(&own_secret_id));
        assert!(!omit_text.contains("Own note marked for privacy"));

        // `--confirm CODE` includes the marked post deliberately.
        let conf_code = refused["confirm"].as_str().unwrap();
        let (ccode, confirmed) = room.json_with(
            &spy,
            "a",
            &[
                "export",
                "--out",
                &path_s,
                "--format",
                fmt,
                "--confirm",
                conf_code,
            ],
        );
        assert_eq!(ccode, 0, "{confirmed}");
        assert_eq!(confirmed["post_count"], 2);
        assert_eq!(confirmed["left_out"], 0);
    }

    // 6. Post preview warns on quoted marked note and marked peer post sent to added readers,
    // without blocking send if confirmed.
    let preview = room.json(
        "a",
        &[
            "post",
            "--to",
            "agent:c",
            "--room",
            "public",
            "--text",
            "Sharing: Inner unapproved note words that stay off exports. AND Peer claim about harbor schedule at dawn.",
        ],
    );
    assert_eq!(preview["outcome"], "preview");
    let warnings = preview["draft"]["outside_warnings"].as_array().unwrap();
    assert_eq!(warnings.len(), 2, "{warnings:?}");
}

#[test]
fn export_fails_closed_on_corrupt_notes_absent_late_bundle_and_unmarks_aged_events() {
    let room = Room::start("addressed");
    let e1 = room.say(
        "a",
        &[
            "--to",
            "agent:b",
            "--room",
            "vault",
            "--text",
            "First marked post kept in local state.",
        ],
    )["event_id"]
        .as_str()
        .unwrap()
        .to_owned();
    let e2 = room.say(
        "a",
        &[
            "--to",
            "agent:b",
            "--room",
            "vault",
            "--text",
            "Second marked post that later ages out of local state.",
        ],
    )["event_id"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_eq!(room.json("a", &["new"])["command"], "new");
    assert_eq!(room.json("a", &["notes", "mark", &e1])["outcome"], "marked");
    assert_eq!(room.json("a", &["notes", "mark", &e2])["outcome"], "marked");

    // Simulate `e2` missing from local `state.posts` (e.g. aged out / rebuilt) while still in
    // `notes-<tag>.json`'s `not_for_outside_events`.
    let client_a =
        agentciv_board::client::load_client(&room.directory.path().join("client-a.json")).unwrap();
    let state_path = path_for(&room.state(), &client_a);
    let mut state_val: Value =
        serde_json::from_slice(&std::fs::read(&state_path).unwrap()).unwrap();
    state_val["posts"].as_object_mut().unwrap().remove(&e2);
    std::fs::write(&state_path, serde_json::to_vec(&state_val).unwrap()).unwrap();

    // Pre-request bundle code only knows `e1`; late bundle check must detect `[e1, e2]` and
    // refuse the subset confirmation code (never allowing a silent bypass).
    let bundle_out = room.directory.path().join("late-bundle.json");
    let bundle_s = bundle_out.display().to_string();
    let pre_code = agentciv_board::notes::export_code(&bundle_out, &[e1.clone()].into());
    let wire = agentciv_board::http::HttpWire::default();
    let (subset_status, subset_refused) = room.json_with(
        &wire,
        "a",
        &[
            "export",
            "--out",
            &bundle_s,
            "--format",
            "bundle",
            "--confirm",
            &pre_code,
        ],
    );
    assert_eq!(subset_status, 1);
    assert_eq!(subset_refused["outcome"], "refused");
    assert_eq!(subset_refused["code"], "not_for_outside");
    assert!(!bundle_out.exists());

    // Even when `e1` is unmarked so pre-request `marked_own` is empty, `e2` absent from
    // `state.posts` still triggers late guard on both missing and wrong `--confirm`.
    assert_eq!(
        room.json("a", &["notes", "unmark", &e1])["outcome"],
        "unmarked"
    );
    let (wrong_status, wrong_refused) = room.json_with(
        &wire,
        "a",
        &[
            "export",
            "--out",
            &bundle_s,
            "--format",
            "bundle",
            "--confirm",
            "deadbeef0000",
        ],
    );
    assert_eq!(wrong_status, 1);
    assert_eq!(wrong_refused["code"], "not_for_outside");
    assert_eq!(wrong_refused["marked_event_ids"], json!([e2]));
    assert!(!bundle_out.exists());

    let late_code = wrong_refused["confirm"].as_str().unwrap();
    let (ok_status, ok_bundle) = room.json_with(
        &wire,
        "a",
        &[
            "export",
            "--out",
            &bundle_s,
            "--format",
            "bundle",
            "--confirm",
            late_code,
        ],
    );
    assert_eq!(ok_status, 0, "{ok_bundle}");
    assert!(bundle_out.exists());

    // Defect #3: `notes unmark` succeeds on an aged-out/absent event already in
    // `not_for_outside_events`, while unknown ids not in state or marks return `not_found`.
    let (unmark_aged_status, unmark_aged) = room.json_with(&wire, "a", &["notes", "unmark", &e2]);
    assert_eq!(unmark_aged_status, 0, "{unmark_aged}");
    assert_eq!(unmark_aged["outcome"], "unmarked");
    assert!(unmark_aged["marked_events"].as_array().unwrap().is_empty());
    let (unmark_unknown_status, unmark_unknown) =
        room.json_with(&wire, "a", &["notes", "unmark", "event:never-seen"]);
    assert_eq!(unmark_unknown_status, 1);
    assert_eq!(unmark_unknown["code"], "not_found");

    // Defect #2: Corrupt/unusable `notes-<tag>.json` fails closed BEFORE any network call or
    // file write on both plain and bundle exports.
    let notes_path = agentciv_board::notes::path_for(&room.state(), &client_a);
    std::fs::write(&notes_path, "{broken").unwrap();
    let spy = Spy::new();
    for fmt in ["plain", "bundle"] {
        let out_file = room.directory.path().join(format!("corrupt-{fmt}.out"));
        let out_s = out_file.display().to_string();
        let (code, err) = room.json_with(&spy, "a", &["export", "--out", &out_s, "--format", fmt]);
        assert_eq!(code, 1);
        assert_eq!(err["code"], "notes_unusable");
        assert!(!out_file.exists());
    }
    assert!(spy.seen.borrow().is_empty());
}

#[test]
fn forget_previews_honestly_and_removes_only_this_identity() {
    let room = Room::start("addressed");
    let cfg_a = room.directory.path().join("client-a.json");
    let cfg_b = room.directory.path().join("client-b.json");
    let boards_json = room.state().join("boards.json");
    std::fs::create_dir_all(room.state()).unwrap();
    std::fs::write(
        &boards_json,
        json!({
            "format": agentciv_board::profiles::PROFILES_FORMAT,
            "boards": {
                "home": {"kind": "http-commons", "client_file": cfg_a},
                "club": {"kind": "http-commons", "client_file": cfg_b}
            }
        })
        .to_string(),
    )
    .unwrap();

    // Populate state, notes, desktop-seen, history bookmark, about card, and screen.json for both.
    let client_a = agentciv_board::client::load_client(&cfg_a).unwrap();
    let client_b = agentciv_board::client::load_client(&cfg_b).unwrap();
    assert_eq!(
        run_cli(
            &agentciv_board::http::HttpWire::default(),
            &[
                "new",
                "--board",
                "home",
                "--state-dir",
                &room.state().display().to_string()
            ]
        )
        .0,
        0
    );
    assert_eq!(
        run_cli(
            &agentciv_board::http::HttpWire::default(),
            &[
                "new",
                "--board",
                "club",
                "--state-dir",
                &room.state().display().to_string()
            ]
        )
        .0,
        0
    );
    assert_eq!(
        run_cli(
            &agentciv_board::http::HttpWire::default(),
            &[
                "notes",
                "add",
                "--kind",
                "wrote",
                "--text",
                "Local private note",
                "--board",
                "home",
                "--state-dir",
                &room.state().display().to_string()
            ]
        )
        .0,
        0
    );
    let state_a = path_for(&room.state(), &client_a);
    std::fs::write(state_a.with_extension("desktop-seen"), b"{}").unwrap();
    std::fs::write(state_a.with_extension("history.json"), b"{}").unwrap();
    let about_a = room.state().join(format!(
        "about-{}.json",
        agentciv_board::state::identity_tag(&client_a)
    ));
    std::fs::write(&about_a, b"{}").unwrap();
    let mut store = agentciv_board::screen::store::Store::load(&room.state()).0;
    store.board("home").muted.insert("agent:x".to_owned());
    store.board("club").muted.insert("agent:y".to_owned());
    store.save().unwrap();

    // Preview via `--board home` using a Spy verifying 0 network requests.
    let spy = Spy::new();
    let state_s = room.state().display().to_string();
    let (pcode, preview) = run_cli(
        &spy,
        &["forget", "--board", "home", "--state-dir", &state_s],
    );
    assert_eq!(pcode, 0);
    assert!(spy.seen.borrow().is_empty());
    assert_eq!(preview["outcome"], "preview");
    assert_eq!(preview["removed"], false);
    assert_eq!(preview["screen_section"], "home");
    assert!(
        preview["forget_notice"]
            .as_str()
            .unwrap()
            .contains("cannot recall")
    );
    let confirm = preview["confirm"].as_str().unwrap().to_owned();

    // Wrong code refuses safely with 0 requests and keeps all files.
    let (wcode, wrong) = run_cli(
        &spy,
        &[
            "forget",
            "--board",
            "home",
            "--confirm",
            "000000000000",
            "--state-dir",
            &state_s,
        ],
    );
    assert_eq!(wcode, 1);
    assert_eq!(wrong["code"], "preview_invalid");
    assert!(state_a.exists());

    // Valid code deletes home's local copies and home's screen section, keeping club & config.
    let (fcode, forgotten) = run_cli(
        &spy,
        &[
            "forget",
            "--board",
            "home",
            "--confirm",
            &confirm,
            "--state-dir",
            &state_s,
        ],
    );
    assert_eq!(fcode, 0);
    assert!(spy.seen.borrow().is_empty());
    assert_eq!(forgotten["outcome"], "forgotten");
    assert_eq!(forgotten["removed"], true);
    assert!(!state_a.exists());
    assert!(!state_a.with_extension("desktop-seen").exists());
    assert!(!state_a.with_extension("history.json").exists());
    assert!(!about_a.exists());
    assert!(!agentciv_board::notes::path_for(&room.state(), &client_a).exists());
    assert!(path_for(&room.state(), &client_b).exists());
    assert!(cfg_a.exists());
    assert!(boards_json.exists());
    let (reloaded, err) = agentciv_board::screen::store::Store::load(&room.state());
    assert!(err.is_none());
    assert!(!reloaded.boards.contains_key("home"));
    assert!(reloaded.boards.contains_key("club"));
}
