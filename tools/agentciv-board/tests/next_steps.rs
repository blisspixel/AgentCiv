//! Integration tests for #610 (`next` vectors), #515 (`audience_delta`), and #521 (`other_record_notices`).

mod common;

use agentciv_board::commands::validate_next_argv;
use agentciv_board::http::{HttpWire, Method, Wire};
use common::{Room, token};
use serde_json::{Value, json};

#[test]
fn next_vectors_from_drafts_preview_and_stale_refusal_execute_cleanly() {
    let room = Room::start("addressed");
    // 1. Create a first draft that moves into saved drafts once a second preview starts.
    let first = room.json(
        "a",
        &[
            "post",
            "--to",
            "agent:b",
            "--to",
            "agent:c",
            "--room",
            "Sketch",
            "--text",
            "First saved body with $LITERAL and 'quotes'",
        ],
    );
    assert_eq!(first["outcome"], "preview");
    for step in first["next"].as_array().unwrap() {
        let argv: Vec<String> = step["argv"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap().to_owned())
            .collect();
        validate_next_argv(&argv).expect("preview next argv validates against command table");
    }

    // Start a second preview so the first moves cleanly into `drafts`.
    room.json("a", &["post", "--to", "agent:b", "--text", "Second draft"]);

    // 2. `drafts` suggests `drafts resume <id>` and `drafts discard <id>`.
    let list = room.json("a", &["drafts"]);
    let resume_argv: Vec<String> = list["next"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["argv"][0] == "drafts" && s["argv"][1] == "resume")
        .unwrap()["argv"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap().to_owned())
        .collect();
    validate_next_argv(&resume_argv).expect("drafts next argv validates");
    let resume_refs: Vec<&str> = resume_argv.iter().map(String::as_str).collect();
    let resumed = room.json("a", &resume_refs);
    assert_eq!(resumed["outcome"], "preview");

    // 3. Stale `--confirm` refusal still suggests a working valid `next[0].argv`.
    let post_argv_bad = [
        "post",
        "--to",
        "agent:b",
        "--to",
        "agent:c",
        "--room",
        "Sketch",
        "--text",
        "First saved body with $LITERAL and 'quotes'",
        "--confirm",
        "000000000000",
    ];
    let (stale_code, stale_refusal) = room.json_with(&HttpWire::default(), "a", &post_argv_bad);
    assert_eq!(stale_code, 1);
    assert_eq!(stale_refusal["code"], "preview_invalid");

    // 4. Directly executing `stale_refusal["next"][0]["argv"]` MUST succeed (`exit 0`, `recorded`)!
    let next_post: Vec<String> = stale_refusal["next"][0]["argv"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap().to_owned())
        .collect();
    validate_next_argv(&next_post).expect("post next argv validates");
    let next_refs: Vec<&str> = next_post.iter().map(String::as_str).collect();
    let (exit_code, recorded) = room.json_with(&HttpWire::default(), "a", &next_refs);
    assert_eq!(exit_code, 0, "{recorded}");
    assert_eq!(recorded["outcome"], "recorded", "{recorded}");
}

#[test]
fn reply_audience_delta_and_missing_parent_warnings_across_roster_changes() {
    let room = Room::start("addressed");
    // A posts direct note to B (when roster is A, B, C).
    let note = room.say("a", &["--to", "agent:b", "--text", "A and B initial note"]);
    let note_id = note["event_id"].as_str().unwrap().to_owned();

    // Sync B's view, then preview widening the reply to include C AND also missing parent.
    room.json("b", &["new"]);
    let widened = room.json(
        "b",
        &[
            "post",
            "--to",
            "agent:a",
            "--to",
            "agent:c",
            "--re",
            &note_id,
            "--text",
            "Adding C to reply",
        ],
    );
    let delta = &widened["draft"]["audience_delta"];
    assert_eq!(delta["parent_available"], true);
    assert_eq!(delta["parent_sender"], "agent:a");
    assert_eq!(delta["added"], json!(["agent:c"]));
    assert_eq!(delta["removed"], json!([]));
    assert_eq!(delta["roster_at_send_time_known"], false);
    assert_eq!(widened["draft"]["roster_at_send_time_known"], false);
    assert!(
        widened["draft"]["classification_basis"]
            .as_str()
            .unwrap()
            .contains("current local client roster")
    );

    let (_, text_out, _) = room.text(
        "b",
        &[
            "post",
            "--to",
            "agent:a",
            "--to",
            "agent:c",
            "--re",
            &note_id,
            "--text",
            "Adding C to reply",
        ],
    );
    assert!(text_out.contains("added vs parent: agent:c"), "{text_out}");
    assert!(text_out.contains("classification basis:"), "{text_out}");

    // Group post (A, B, C) followed by removing B in reply under changed roster (D added, B absent).
    let group_post = room.say(
        "a",
        &[
            "--to",
            "agent:b",
            "--to",
            "agent:c",
            "--text",
            "Three-way topic",
        ],
    );
    let group_id = group_post["event_id"].as_str().unwrap().to_owned();
    room.json("c", &["new"]);
    room.write_client("c", common::WORLD, &["agent:a", "agent:c", "agent:d"]);
    let narrowed = room.json(
        "c",
        &[
            "post",
            "--to",
            "agent:a",
            "--re",
            &group_id,
            "--text",
            "Leaving B out under changed roster",
        ],
    );
    assert_eq!(
        narrowed["draft"]["audience_delta"]["removed"],
        json!(["agent:b"])
    );

    // Missing parent renders explicit parent_available: false.
    let missing_parent = room.json(
        "c",
        &[
            "post",
            "--to",
            "agent:a",
            "--re",
            "event:missing-parent-999",
            "--text",
            "Reply with missing parent",
        ],
    );
    assert_eq!(
        missing_parent["draft"]["audience_delta"]["parent_available"],
        false
    );
    assert_eq!(missing_parent["sent"], false);
}

#[test]
fn returning_reader_sees_non_message_artifact_notices_in_new_and_rooms() {
    let room = Room::start("addressed");
    // Submit a valid collaboration revision record directly to POST /collaborate.
    let collab = json!({
        "protocol_version": "0.1-draft",
        "type": "artifact_revision",
        "id": "sub:rev-notice-1",
        "artifact_id": "artifact:guide-1",
        "world": common::WORLD,
        "from": "agent:a",
        "to": ["agent:b"],
        "media_type": "application/json",
        "body": {"text": "First revision body"}
    })
    .to_string();
    let (status, ans) = HttpWire::default()
        .request(
            Method::Post,
            &format!("{}/collaborate", room.origin),
            Some(&token("a")),
            Some(collab.as_bytes()),
            &[],
        )
        .unwrap();
    assert_eq!(status, 200, "{}", String::from_utf8_lossy(&ans));
    let ev_id: Value = serde_json::from_slice(&ans).unwrap();
    let expected_ev = ev_id["event_id"].as_str().unwrap().to_owned();

    // Returning reader B sees the notice in `new`, `rooms`, and terminal output.
    let new_json = room.json("b", &["new"]);
    let notices = new_json["other_record_notices"].as_array().unwrap();
    assert!(
        notices
            .iter()
            .any(|n| n["event_id"] == expected_ev && n["kind"] == "artifact.recorded"),
        "{new_json}"
    );
    let rooms_json = room.json("b", &["rooms"]);
    assert_eq!(rooms_json["other_records"], 1);
    assert!(
        rooms_json["other_record_notices"]
            .as_array()
            .unwrap()
            .iter()
            .any(|n| n["event_id"] == expected_ev)
    );
    let (_, rooms_text, _) = room.text("b", &["rooms"]);
    assert!(
        rooms_text.contains("notice (artifact.recorded"),
        "{rooms_text}"
    );
}

#[test]
fn latest_notices_and_older_tombstones_remain_reachable_without_read_marks() {
    let room = Room::start("addressed");
    let submit = |request: Value| {
        let (status, body) = HttpWire::default()
            .request(
                Method::Post,
                &format!("{}/collaborate", room.origin),
                Some(&token("a")),
                Some(request.to_string().as_bytes()),
                &[],
            )
            .unwrap();
        assert_eq!(status, 200, "{}", String::from_utf8_lossy(&body));
    };
    let revision = |n: usize| {
        submit(json!({
            "protocol_version":"0.1-draft","type":"artifact_revision","id":format!("sub:r{n}"),
            "artifact_id":format!("artifact:r{n}"),"world":common::WORLD,
            "from":"agent:a","to":["agent:b"],"media_type":"application/json","body":{"text":"fixture"}
        }))
    };
    revision(1);
    room.say("a", &["--to", "agent:b", "--text", "still unread"]);
    for n in 2..=21 {
        revision(n);
    }
    let initial = room.json("b", &["new", "--peek"]);
    let page = initial["other_record_notices"].as_array().unwrap();
    assert_eq!(page.len(), 20);
    assert_eq!(page[0]["sequence"], 3);
    assert_eq!(page[19]["sequence"], 22);
    assert_eq!(initial["next_notice_before"], 3);
    assert!(
        room.text("b", &["new", "--peek"])
            .1
            .contains("rooms --before-notice 3")
    );
    submit(json!({
        "protocol_version":"0.1-draft","type":"withdrawal","id":"sub:withdraw-r1",
        "artifact_id":"artifact:r1","world":common::WORLD,"from":"agent:a","target_from":"agent:a","revision":1
    }));
    revision(22);
    let older = ["rooms", "--before-notice", "3"];
    let prior = room.json("b", &older);
    assert_eq!(prior["other_record_notices"].as_array().unwrap().len(), 1);
    assert_eq!(
        prior["other_record_notices"][0]["kind"],
        "artifact.withdrawn"
    );
    assert!(prior["next_notice_before"].is_null());
    assert!(
        room.text("b", &older)
            .1
            .contains("notice (artifact.withdrawn")
    );
    assert_eq!(room.json("b", &["new", "--peek"])["unread"], 1);
    assert_eq!(room.json("b", &["rooms"])["next_notice_before"], 4);
    assert!(
        room.json("c", &older)["other_record_notices"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    for invalid in ["0", "-1", "+1", "9223372036854775808"] {
        let args = ["rooms", "--before-notice", invalid];
        assert_ne!(room.text("b", &args).0, 0);
        assert!(validate_next_argv(&args.map(str::to_owned)).is_err());
    }
}
