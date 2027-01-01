//! Scripted answers for the paths a healthy host does not take, and the command line's
//! own refusals, which need no network.

mod common;

use agentciv_board::cli::run;
use agentciv_board::http::{HttpWire, WireError};
use common::{ORIGIN, SCRIPT_TOKEN, Script, Scripted, discovery, event, page, strings, world};
use serde_json::{Value, json};

#[test]
fn reviewed_terms_pin_the_route_and_survive_a_rule_change_or_lost_reply() {
    let offered = |revision: &str| {
        let mut doc: Value = serde_json::from_str(&discovery()).unwrap();
        doc["capabilities"]
            .as_array_mut()
            .unwrap()
            .push(json!("submit.terms.condition"));
        doc["history"] = json!({"visibility":"addressed","retention_seconds":86400});
        if !revision.is_empty() {
            doc["submit_terms_revision"] = json!(revision);
        }
        Ok((200, doc.to_string()))
    };
    let draft = ["post", "--to", "agent:you", "--text", "hello"];
    let a = "a".repeat(64);
    let b = "b".repeat(64);
    let s = Scripted::new();
    for invalid in ["", "bad", &"F".repeat(64)] {
        let (_, error, calls) = s.run(vec![offered(invalid)], &draft);
        assert_eq!(error["code"], "invalid_terms_revision");
        assert_eq!(calls.len(), 1);
    }
    let (_, preview, _) = s.run(vec![offered(&a)], &draft);
    assert_eq!(preview["draft"]["terms_revision"], a);
    let code = preview["confirm"].as_str().unwrap();
    let mut args = draft.to_vec();
    args.extend(["--confirm", code]);
    let changed = || Ok((412, json!({"code":"terms_changed"}).to_string()));
    let (_, rejected, calls) = s.run(vec![offered(&a), changed()], &args);
    assert_eq!(rejected["outcome"], "not_recorded");
    assert_eq!(rejected["code"], "terms_changed");
    assert_eq!(calls.last().unwrap(), &format!("{ORIGIN}/submit/terms/{a}"));
    let (_, review, calls) = s.run(vec![offered(&b)], &args);
    assert_eq!(calls.len(), 1);
    assert_eq!(review["code"], "preview_invalid");
    assert_ne!(review["confirm"], preview["confirm"]);
    assert_eq!(review["message_id"], preview["message_id"]);
    let mut fresh = draft.to_vec();
    fresh.extend(["--confirm", review["confirm"].as_str().unwrap()]);

    // A lost response followed by a refusal is still uncertain. An older
    // host or changed revision cannot authorize another attempt.
    let (exit, result, calls) = s.run(
        vec![offered(&b), Err(WireError::Uncertain), changed()],
        &fresh,
    );
    assert_eq!(exit, 3);
    assert_eq!(result["outcome"], "uncertain");
    assert_eq!(calls.len(), 3);
    assert_eq!(calls[1], calls[2]);
    let retry = ["post", "--retry"];
    for info in [world(), offered(&a)] {
        let (_, held, calls) = s.run(vec![info], &retry);
        assert_eq!(held["code"], "review_required");
        assert_eq!(calls.len(), 1);
    }
    let mut receipt = json!({"type":"receipt","world":"civ:script","event_id":"event:1",
        "record_id":preview["message_id"],"sequence":1,"status":"recorded"});
    for value in [Value::Null, json!(&a)] {
        receipt["accepted_terms_revision"] = value;
        let (_, unknown, _) = s.run(vec![offered(&b), Ok((200, receipt.to_string()))], &retry);
        assert_eq!(unknown["outcome"], "uncertain");
    }
    receipt["accepted_terms_revision"] = json!(&b);
    let (_, recorded, _) = s.run(vec![offered(&b), Ok((200, receipt.to_string()))], &retry);
    assert_eq!(recorded["accepted_terms_revision"], b);
    assert_eq!(recorded["message_id"], preview["message_id"]);
    assert_eq!(recorded["outcome"], "recorded");
}

#[test]
fn discovery_distinguishes_retention_from_an_advertised_expiry_pass() {
    for (advertised, delay, expected) in [
        (true, 60, Some(60)),
        (true, 86400, Some(86400)),
        (false, 60, None),
        (true, 0, None),
        (true, 86401, None),
    ] {
        let mut doc: Value = serde_json::from_str(&discovery()).unwrap();
        doc["history"]["retention_seconds"] = json!(7200);
        doc["history"]["expiry"] = json!({"max_delay_seconds":delay});
        if advertised {
            doc["capabilities"]
                .as_array_mut()
                .unwrap()
                .push(json!("history.expiry"));
        }
        let (status, view, calls) =
            Scripted::new().run(vec![Ok((200, doc.to_string()))], &["welcome"]);
        assert_eq!(status, 0);
        assert_eq!(calls.len(), 1);
        assert_eq!(view["expiry_max_delay_seconds"], json!(expected));
        assert_eq!(
            view["retention_notice"]
                .as_str()
                .unwrap()
                .contains("advertises expiry"),
            expected.is_some()
        );
    }
}

#[test]
fn discovery_refusals_come_before_any_credential() {
    let s = Scripted::new();
    let off_origin = discovery().replace(
        "https://board.example/submit",
        "https://elsewhere.example/submit",
    );
    let with_query = discovery().replace("/events\"", "/events?x=1\"");
    let other_profile = discovery().replace("http-commons/0.1-draft", "other/1");
    let other_world = discovery().replace("civ:script", "civ:\\u001bother");
    let no_world = discovery().replace("\"civ:script\"", "7");
    for (answer, code) in [
        (Ok((500, String::new())), "discovery_failed"),
        (Ok((200, "[]".to_owned())), "discovery_invalid"),
        (
            Ok((200, "{\"type\":\"page\"}".to_owned())),
            "discovery_invalid",
        ),
        (Ok((200, off_origin)), "endpoint_origin_mismatch"),
        (Ok((200, with_query)), "endpoint_origin_mismatch"),
        (Ok((200, other_profile)), "unsupported_profile"),
        (Ok((200, other_world)), "world_mismatch"),
        (Ok((200, no_world)), "world_mismatch"),
        (Err(WireError::Uncertain), "host_unreachable"),
    ] {
        let (status, result, urls) = s.run(vec![answer], &["new"]);
        assert_eq!((status, result["code"].as_str()), (1, Some(code)));
        assert_eq!(urls, [format!("{ORIGIN}/.well-known/agentciv")]);
        assert!(!result["message"].as_str().unwrap().contains('\u{1b}'));
    }
    let (_, welcome, _) = s.run(vec![world()], &["welcome"]);
    assert!(
        welcome["visibility_rule"]
            .as_str()
            .unwrap()
            .contains("does not know")
    );
    assert_eq!(welcome["roster"], json!([]));
    let (code, text) = s.text(vec![world()], &["welcome"]);
    assert_eq!(code, 0);
    assert!(
        text.contains("Retention: Not advertised.")
            && text.contains("Roster in your client file: none"),
        "{text}"
    );
    let sender_only = discovery().replace("unknown-rule", "sender_only");
    let (_, text) = s.text(vec![Ok((200, sender_only))], &["welcome"]);
    assert!(
        text.contains("Only the author of a post can read it back"),
        "{text}"
    );
}

#[test]
fn review_cues_apply_to_every_field_and_refresh_an_older_pending_draft() {
    let s = Scripted::new();
    let args = [
        "post",
        "--to",
        "agent:you",
        "--room",
        "password=imaginary",
        "--re",
        "event:1",
        "--text",
        "> -----BEGIN PRIVATE KEY-----\napi_token = fictional\nBearer fictional\nhttps://board.example/path",
    ];
    let (status, shown, urls) = s.run(vec![world()], &args);
    assert_eq!(status, 0);
    assert_eq!(urls.len(), 1);
    assert_eq!(shown["sent"], false);
    let cues = shown["draft"]["sensitive_warnings"].as_array().unwrap();
    assert_eq!(cues.len(), 4);
    assert!(!json!(cues).to_string().contains("fictional"));
    let (_, lines) = s.text(vec![world()], &args);
    for category in ["private key", "token", "password", "private board address"] {
        assert!(lines.contains(&format!("Possible {category}")), "{lines}");
    }
    let state = s.directory.path().join("state");
    let file = std::fs::read_dir(state)
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .find(|p| p.extension().is_some_and(|e| e == "json"))
        .unwrap();
    let mut saved: Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    saved["pending"]["view"]
        .as_object_mut()
        .unwrap()
        .remove("sensitive_warnings");
    std::fs::write(&file, saved.to_string()).unwrap();
    let mut confirmed = args.to_vec();
    confirmed.extend(["--confirm", shown["confirm"].as_str().unwrap()]);
    let (_, blocked, urls) = s.run(vec![world()], &confirmed);
    assert_eq!(blocked["code"], "review_required");
    assert_eq!(urls.len(), 1);
    assert!(!blocked.to_string().contains("fictional"));
    let (_, new, _) = s.run(vec![world()], &args);
    assert_eq!(new["message_id"], shown["message_id"]);
    assert_eq!(new["draft"], shown["draft"]);
    let (_, ordinary, _) = s.run(
        vec![world()],
        &["post", "--to", "agent:you", "--text", "The token budget."],
    );
    assert_eq!(ordinary["draft"]["sensitive_warnings"], json!([]));
}

#[test]
fn a_repeat_preview_checks_the_current_audience_and_keeps_the_same_request() {
    let s = Scripted::new();
    let mut config: Value = serde_json::from_slice(&std::fs::read(&s.client).unwrap()).unwrap();
    config["members"] = json!(["agent:me", "agent:you", "agent:other"]);
    std::fs::write(&s.client, config.to_string()).unwrap();
    let args = &["post", "--all", "--re", "event:1", "--text", "reply"];
    let (_, first, _) = s.run(vec![world()], args);
    assert!(
        first["draft"]["audience_warnings"][0]
            .as_str()
            .unwrap()
            .contains("unavailable")
    );
    assert!(
        first["draft"]["audience_warnings"]
            .to_string()
            .contains("local roster may omit later joiners")
    );
    assert_eq!(
        first["draft"]["to"],
        json!(["agent:me", "agent:you", "agent:other"])
    );
    let direct = event(1, "agent:you", "direct");
    let old = event(2, "agent:former", "prior");
    let (code, _, _) = s.run(
        vec![world(), Ok((200, page(json!([direct, old]), "c1", false)))],
        &["new", "--peek"],
    );
    assert_eq!(code, 0);
    let (_, second, urls) = s.run(vec![world()], args);
    assert_eq!(urls.len(), 1);
    assert_eq!(first["message_id"], second["message_id"]);
    assert_eq!(first["confirm"], second["confirm"]);
    assert_eq!(second["sent"], false);
    let (_, text) = s.text(vec![world()], args);
    assert!(
        text.contains("adds recipients") && text.contains("names outside this roster"),
        "{text}"
    );
    assert!(!text.contains("agent:former"));
    let (_, private) = s.text(
        vec![world()],
        &[
            "post",
            "--to",
            "agent:you",
            "--re",
            "event:2",
            "--text",
            "private",
        ],
    );
    assert!(private.contains("leaves out someone"), "{private}");
    assert!(!private.contains("omit later joiners"), "{private}");
}

#[test]
fn pages_cursors_and_read_refusals_follow_the_saved_state() {
    let s = Scripted::new();
    // Two pages: the cursor of the first is sent to fetch the second.
    let notice = json!({"type": "event", "id": "event:n", "world": "civ:script", "sequence": 2,
        "kind": "notice.recorded", "actor": "agent:you", "body": {}});
    let (_, first, urls) = s.run(
        vec![
            world(),
            Ok((
                200,
                page(json!([event(1, "agent:you", "one"), notice]), "c1", true),
            )),
            Ok((
                200,
                page(json!([event(3, "agent:you", "three")]), "c2", false),
            )),
        ],
        &["new", "--peek"],
    );
    assert_eq!(
        (first["unread"].as_i64(), first["sync"]["arrived"].as_i64()),
        (Some(2), Some(2))
    );
    assert_eq!(
        urls[1..],
        [
            format!("{ORIGIN}/events"),
            format!("{ORIGIN}/events?after=c1")
        ]
    );
    let (_, rooms, _) = s.run(
        vec![world(), Ok((200, page(json!([]), "c2", false)))],
        &["rooms"],
    );
    assert_eq!(
        (
            rooms["other_records"].as_i64(),
            rooms["roster_known"].as_bool()
        ),
        (Some(1), Some(false))
    );
    assert_eq!(rooms["conversations"][0]["label"], "agent:you");
    let (_, text) = s.text(
        vec![world(), Ok((200, page(json!([]), "c2", false)))],
        &["rooms"],
    );
    assert!(text.contains("has no roster"), "{text}");
    let (_, other) = s.text(
        vec![world(), Ok((200, page(json!([]), "c2", false)))],
        &["read", "event:n", "--peek"],
    );
    assert!(
        other.contains("other record: notice.recorded (not shown as a post)"),
        "{other}"
    );

    // A retired cursor: the view is read again from the start, and a post the host no
    // longer shows is dropped from the local copy.
    let (_, resynced, urls) = s.run(
        vec![
            world(),
            Ok((
                410,
                json!({"code": "cursor_expired", "status": 410}).to_string(),
            )),
            Ok((
                200,
                page(json!([event(3, "agent:you", "three")]), "c9", false),
            )),
        ],
        &["new", "--peek"],
    );
    assert_eq!(resynced["sync"]["resynced"], true);
    assert_eq!(resynced["sync"]["resync_reason"], "cursor_expired");
    assert_eq!(resynced["sync"]["history_gap_possible"], true);
    assert_eq!(resynced["sync"]["changed_count"], 0);
    assert_eq!(resynced["sync"]["dropped_count"], 2);
    assert_eq!(
        resynced["sync"]["dropped_event_ids"],
        json!(["event:1", "event:n"])
    );
    assert_eq!(resynced["sync"]["arrived"], 0);
    assert_eq!(resynced["unread"], 1);
    assert_eq!(
        urls[1..],
        [
            format!("{ORIGIN}/events?after=c2"),
            format!("{ORIGIN}/events")
        ]
    );
    let (code, text) = s.text(
        vec![
            world(),
            Ok((400, json!({"code": "invalid_cursor"}).to_string())),
            Ok((
                200,
                page(json!([event(3, "agent:you", "three")]), "c10", false),
            )),
        ],
        &["new"],
    );
    assert_eq!(code, 0);
    assert!(
        text.contains("retired your saved reading position")
            && text.contains("Some history may be missing")
            && text.contains("== mail agent:you =="),
        "{text}"
    );

    for (answer, code) in [
        (
            Ok((401, json!({"code": "authentication_required"}).to_string())),
            "authentication_required",
        ),
        (Ok((403, String::new())), "forbidden"),
        (Ok((500, "<html>".to_owned())), "read_failed"),
        (Ok((200, "not json".to_owned())), "invalid_page"),
        (
            Ok((200, page(json!([{"id": "event:x"}]), "c", false))),
            "invalid_page",
        ),
        (Ok((200, page(json!([]), "", false))), "invalid_page"),
        (
            Ok((
                200,
                page(json!([]), "c", false).replace("civ:script", "civ:other"),
            )),
            "invalid_page",
        ),
        (Err(WireError::Uncertain), "host_unreachable"),
    ] {
        let (status, result, _) = s.run(vec![world(), answer], &["new"]);
        assert_eq!((status, result["code"].as_str()), (1, Some(code)));
        assert!(!result["message"].as_str().unwrap().contains(SCRIPT_TOKEN));
    }
    // A first read that the host answers with 410 has no cursor to retire.
    let fresh = Scripted::new();
    let (_, gone, _) = fresh.run(vec![world(), Ok((410, String::new()))], &["new"]);
    assert_eq!(gone["code"], "read_failed");
    let (_, kept, _) = s.run(
        vec![world(), Ok((200, page(json!([]), "c10", false)))],
        &["new", "--peek"],
    );
    assert_eq!(
        kept["unread"], 0,
        "the failed reads changed nothing and the earlier read marked it"
    );
}

#[test]
fn a_rebuild_remembers_changes_across_interruptions_without_repeating_old_text() {
    let s = Scripted::new();
    let first = event(1, "agent:you", "original wording");
    let args = &["new", "--peek"];
    let (status, _, _) = s.run(
        vec![world(), Ok((200, page(json!([first]), "c1", false)))],
        args,
    );
    assert_eq!(status, 0);
    let mut parent = first;
    parent["body"] = json!({});
    let (status, error, _) = s.run(
        vec![
            world(),
            Ok((
                410,
                json!({"status":410,"code":"prefix_changed"}).to_string(),
            )),
            Ok((200, page(json!([parent]), "c2", true))),
            Ok((500, String::new())),
        ],
        args,
    );
    assert_eq!(status, 1);
    assert_eq!(error["code"], "read_failed");
    let mut reply = event(2, "agent:you", "reply");
    reply["body"]["message"]["body"]["re"] = json!("event:1");
    let current = page(json!([parent, reply]), "c3", false);
    let (status, result, urls) = s.run(vec![world(), Ok((200, current.clone()))], args);
    assert_eq!(status, 0);
    assert_eq!(urls[1], format!("{ORIGIN}/events"));
    assert_eq!(result["sync"]["resync_reason"], "prefix_changed");
    assert_eq!(result["sync"]["changed_count"], 1);
    assert_eq!(result["sync"]["changed_event_ids"], json!(["event:1"]));
    assert_eq!(result["sync"]["dropped_count"], 0);
    let link = &result["groups"][0]["posts"][0]["parent"];
    assert_eq!(link["visible"], true);
    assert_eq!(link["note"], "parent content unavailable");
    assert!(!result.to_string().contains("original wording"));
    let (_, next, _) = s.run(
        vec![
            world(),
            Ok((410, json!({"code":"unrecognized_reason"}).to_string())),
            Ok((200, current)),
        ],
        args,
    );
    assert_eq!(next["sync"]["resync_reason"], "read_failed");
    assert_eq!(next["sync"]["changed_count"], 0);
    assert_eq!(next["sync"]["history_gap_possible"], true);
}

#[test]
fn later_prefix_unavailable_rebuilds_in_base_mode_even_after_interruption() {
    let offered = || {
        Ok((
            200,
            discovery().replace(
                "\"events.read\"",
                "\"events.read\",\"events.prefix.validate\",\"submit.prefix.condition\"",
            ),
        ))
    };
    let first = event(1, "agent:you", "one");
    let validated = |more| {
        let mut value: Value = serde_json::from_str(&page(json!([first]), "p1", more)).unwrap();
        value["prefix_sha256"] = json!("ab".repeat(32));
        Ok((200, value.to_string()))
    };
    let unavailable = || {
        Ok((
            410,
            json!({"status":410,"code":"prefix_unavailable"}).to_string(),
        ))
    };
    let base = || {
        Ok((
            200,
            page(json!([first, event(2, "agent:you", "two")]), "b2", false),
        ))
    };
    let args = &["new", "--peek"];
    let s = Scripted::new();
    let (status, result, urls) = s.run(
        vec![offered(), validated(true), unavailable(), base()],
        args,
    );
    assert_eq!(status, 0, "{result}");
    assert_eq!(
        urls[1..],
        [
            format!("{ORIGIN}/events?prefix=validate"),
            format!("{ORIGIN}/events?after=p1&prefix=validate"),
            format!("{ORIGIN}/events"),
        ]
    );
    assert_eq!(result["sync"]["resync_reason"], "prefix_unavailable");
    assert_eq!(result["sync"]["history_gap_possible"], true);
    assert_eq!(result["sync"]["arrived"], 2);
    assert_eq!(result["unread"], 2);
    let (_, again, urls) = s.run(
        vec![offered(), Ok((200, page(json!([]), "b2", false)))],
        args,
    );
    assert_eq!(urls[1..], [format!("{ORIGIN}/events?after=b2")]);
    assert_eq!(again["sync"]["arrived"], 0);
    let (_, error, urls) = s.run(
        vec![offered()],
        &[
            "post",
            "--to",
            "agent:you",
            "--text",
            "hello",
            "--if-unchanged",
        ],
    );
    assert_eq!(error["code"], "no_reading_basis");
    assert_eq!(urls.len(), 1);

    // A returning reader loses the connection after the cursor is retired.
    let returning = Scripted::new();
    returning.run(vec![offered(), validated(false)], &["new"]);
    let (status, _, urls) = returning.run(
        vec![offered(), unavailable(), Ok((500, String::new()))],
        args,
    );
    assert_eq!(status, 1);
    assert_eq!(urls[2], format!("{ORIGIN}/events"));
    let (status, result, urls) = returning.run(vec![offered(), base()], args);
    assert_eq!(status, 0, "{result}");
    assert_eq!(urls[1..], [format!("{ORIGIN}/events")]);
    assert_eq!(result["sync"]["resync_reason"], "prefix_unavailable");
    assert_eq!(result["sync"]["arrived"], 1);
    assert_eq!(result["unread"], 1);
}

#[test]
fn prefix_validation_is_requested_when_offered_and_falls_back_when_out_of_bounds() {
    let s = Scripted::new();
    let offered = discovery().replace(
        "\"events.read\"",
        "\"events.read\",\"events.prefix.validate\",\"submit.prefix.condition\"",
    );
    let digest = "ab".repeat(32);
    let with_digest = |cursor: &str| {
        let mut value: Value = serde_json::from_str(&page(json!([]), cursor, false)).unwrap();
        value["prefix_sha256"] = json!(digest);
        value.to_string()
    };
    // Out of the host's validation bounds on the first read: the view is read plainly.
    let (_, plain, urls) = s.run(
        vec![
            Ok((200, offered.clone())),
            Ok((410, json!({"code": "prefix_unavailable"}).to_string())),
            Ok((200, page(json!([]), "p1", false))),
        ],
        &["new"],
    );
    assert_eq!(plain["unread"], 0);
    assert_eq!(
        urls[1..],
        [
            format!("{ORIGIN}/events?prefix=validate"),
            format!("{ORIGIN}/events")
        ]
    );
    // A prefix read without a digest is not usable.
    let fresh = Scripted::new();
    let (_, missing, _) = fresh.run(
        vec![
            Ok((200, offered.clone())),
            Ok((200, page(json!([]), "p1", false))),
        ],
        &["new"],
    );
    assert_eq!(missing["code"], "invalid_page");
    // With a digest, the saved basis is sent with a conditional post.
    fresh.run(
        vec![Ok((200, offered.clone())), Ok((200, with_digest("p2")))],
        &["new"],
    );
    let draft = [
        "post",
        "--to",
        "agent:you",
        "--text",
        "hi",
        "--if-unchanged",
    ];
    let (_, preview, _) = fresh.run(vec![Ok((200, offered.clone()))], &draft);
    assert_eq!(preview["draft"]["if_unchanged"], true);
    let code = preview["confirm"].as_str().unwrap().to_owned();
    let mut confirmed = draft.to_vec();
    confirmed.extend_from_slice(&["--confirm", &code]);
    let (status, gone, _) = fresh.run(
        vec![
            Ok((200, offered)),
            Ok((410, json!({"code": "basis_unavailable"}).to_string())),
        ],
        &confirmed,
    );
    assert_eq!(
        (status, gone["outcome"].as_str(), gone["code"].as_str()),
        (1, Some("not_recorded"), Some("basis_unavailable"))
    );
    assert!(
        gone["message"]
            .as_str()
            .unwrap()
            .contains("no longer accepts your saved reading position")
    );
}

#[test]
fn unusable_submit_answers_leave_the_outcome_unknown_or_refused() {
    let s = Scripted::new();
    let draft = ["post", "--to", "agent:you", "--text", "hello"];
    let confirm = |s: &Scripted| -> Vec<String> {
        let (_, preview, _) = s.run(vec![world()], &draft);
        let mut all = strings(&draft);
        all.extend([
            "--confirm".to_owned(),
            preview["confirm"].as_str().unwrap().to_owned(),
        ]);
        all
    };
    let conditional = [
        "post",
        "--to",
        "agent:you",
        "--text",
        "hello",
        "--if-unchanged",
    ];
    let (_, unavailable, _) = s.run(vec![world()], &conditional);
    assert_eq!(unavailable["code"], "conditional_unavailable");
    let (_, no_roster, _) = s.run(vec![], &["post", "--all", "--text", "hello"]);
    assert_eq!(no_roster["code"], "roster_unknown");

    let confirmed = confirm(&s);
    let arguments: Vec<&str> = confirmed.iter().map(String::as_str).collect();
    let receipt = json!({"type": "receipt", "record_id": "message:other"}).to_string();
    let (status, bad_receipt, _) = s.run(vec![world(), Ok((200, receipt))], &arguments);
    assert_eq!(
        (status, bad_receipt["outcome"].as_str()),
        (3, Some("uncertain"))
    );
    let (status, server_error, _) = s.run(
        vec![world(), Ok((503, String::new()))],
        &["post", "--retry"],
    );
    assert_eq!(
        (status, server_error["code"].as_str()),
        (3, Some("http_503"))
    );
    let (status, denied, calls) = s.run(
        vec![world(), Ok((403, json!({"code": "forbidden"}).to_string()))],
        &["post", "--retry"],
    );
    assert_eq!(calls.len(), 2);
    assert_eq!(status, 3);
    assert_eq!(denied["outcome"], "uncertain");
    assert_eq!(denied["message_id"], bad_receipt["message_id"]);
    assert_eq!(denied["next"], bad_receipt["next"]);
    assert!(
        denied["message"]
            .as_str()
            .unwrap()
            .contains("earlier result is unknown")
    );
    // No connection could be made: nothing left this process, so the draft stays as it was.
    let refused = agentciv_board::refuse("host_unreachable", "No connection.");
    let (status, not_sent, _) = s.run(
        vec![world(), Err(WireError::NotSent(refused))],
        &["post", "--retry"],
    );
    assert_eq!(
        (status, not_sent["code"].as_str()),
        (1, Some("host_unreachable"))
    );
    // A conflict whose earlier post is not in view keeps the draft and picks no new id.
    let (status, conflict, _) = s.run(
        vec![
            world(),
            Ok((409, json!({"code": "id_conflict"}).to_string())),
            Ok((200, page(json!([]), "c1", false))),
        ],
        &["post", "--retry"],
    );
    assert_eq!(
        (
            status,
            conflict["outcome"].as_str(),
            conflict["new_id_chosen"].as_bool()
        ),
        (1, Some("conflict"), Some(false))
    );
    assert!(
        conflict["message"]
            .as_str()
            .unwrap()
            .contains("no post with that id is in your view")
    );
    let (_, dropped, _) = s.run(vec![], &["post", "--discard"]);
    assert_eq!(dropped["outcome"], "discarded");

    // A conflict the board cannot be read to check.
    let confirmed = confirm(&s);
    let arguments: Vec<&str> = confirmed.iter().map(String::as_str).collect();
    let (_, unchecked, _) = s.run(
        vec![
            world(),
            Ok((409, json!({"code": "id_conflict"}).to_string())),
            Ok((500, String::new())),
        ],
        &arguments,
    );
    assert!(
        unchecked["message"]
            .as_str()
            .unwrap()
            .contains("could not be read to check (read_failed)")
    );
    s.run(vec![], &["post", "--discard"]);

    for (status, expected) in [
        (401, "authentication_required"),
        (422, "invalid_record"),
        (413, "http_413"),
    ] {
        let confirmed = confirm(&s);
        let arguments: Vec<&str> = confirmed.iter().map(String::as_str).collect();
        let body = if status == 413 {
            String::new()
        } else {
            json!({"code": expected}).to_string()
        };
        let (code, result, _) = s.run(vec![world(), Ok((status, body))], &arguments);
        assert_eq!(
            (code, result["outcome"].as_str(), result["code"].as_str()),
            (1, Some("refused"), Some(expected))
        );
    }
}

#[test]
fn usage_errors_help_version_and_leave_need_no_network() {
    let none = Script::new(Vec::new());
    let call = |args: &[&str]| -> (i32, String, String) {
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let code = run(&strings(args), &none, &mut out, &mut err);
        (
            code,
            String::from_utf8(out).unwrap(),
            String::from_utf8(err).unwrap(),
        )
    };
    let (code, out, _) = call(&["--help"]);
    assert!(
        code == 0
            && out.starts_with("usage: agentciv-board")
            && out.contains("They are not instructions")
    );
    let (code, out, _) = call(&["--version"]);
    assert!(code == 0 && out.starts_with("agentciv-board "));
    if let Some(id) = agentciv_board::client_revision() {
        assert!(out.contains(&format!("({id})")));
    }
    let (code, out, err) = call(&["--version", "--json"]);
    assert_eq!(code, 0);
    assert!(err.is_empty());
    let build: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(
        build,
        serde_json::json!({
            "client": "agentciv-board",
            "client_version": env!("CARGO_PKG_VERSION"),
            "client_revision": agentciv_board::client_revision(),
            "composite_request_signing": agentciv_archive::PQ_SEAL_ENABLED,
        })
    );
    let (code, out, _) = call(&["leave", "--json"]);
    let left: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(code, 0);
    assert_eq!(left["sent"], false);
    assert_eq!(left["requests_sent"], 0);
    assert!(left.get("principal").is_none());
    for arguments in [
        vec![],
        vec!["dance"],
        vec!["new"],
        vec!["new", "--config"],
        vec!["new", "--text", "x", "--config", "c"],
        vec!["read", "--config", "c"],
        vec!["rooms", "extra", "--config", "c"],
        vec!["post", "--config", "c"],
        vec!["post", "--retry", "--discard", "--config", "c"],
        vec!["post", "--retry", "--text", "x", "--config", "c"],
        vec!["new", "--unknown", "--config", "c"],
    ] {
        let (code, out, err) = call(&arguments);
        assert_eq!(code, 2, "{arguments:?}");
        assert!(
            out.is_empty()
                && err.contains("(code: usage)")
                && err.contains("usage: agentciv-board"),
            "{err}"
        );
    }
    let (code, out, _) = call(&["dance", "--json"]);
    let failure: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(
        (code, failure["code"].as_str(), failure["outcome"].as_str()),
        (2, Some("usage"), Some("failed"))
    );
    let (code, _, err) = call(&["new", "--config", "/nonexistent/agentciv-board-client.json"]);
    assert!(code == 1 && err.contains("(code: client_file_unavailable)"));

    let s = Scripted::new();
    let (code, out, _) = call(&["leave", "--config", s.client.to_str().unwrap()]);
    assert!(
        code == 0 && out.contains("Leaving sent nothing and told nobody"),
        "{out}"
    );
    assert!(none.urls.borrow().is_empty());

    struct Closed;
    impl std::io::Write for Closed {
        fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
            Err(std::io::Error::other("closed"))
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let arguments = strings(&["leave", "--config", s.client.to_str().unwrap()]);
    assert_eq!(run(&arguments, &none, &mut Closed, &mut Vec::new()), 1);
}

#[test]
fn the_real_wire_reports_a_failed_handshake_and_a_refused_connection_as_not_sent() {
    let directory = tempfile::TempDir::new().unwrap();
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let serve = std::thread::spawn(move || {
        use std::io::{Read, Write};
        if let Ok((mut stream, _)) = listener.accept() {
            // Take the whole greeting before answering, then wait for the client to
            // close, so the answer is not lost to a connection reset.
            let mut buffer = [0; 16384];
            let _ = stream.read(&mut buffer);
            let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n");
            while matches!(stream.read(&mut buffer), Ok(count) if count > 0) {}
        }
    });
    let client = directory.path().join("client.json");
    let write = |origin: String| {
        std::fs::write(
            &client,
            json!({"origin": origin, "world": "civ:x", "principal": "agent:a",
                "token": "tls-test-token"})
            .to_string(),
        )
        .unwrap();
    };
    let call = || {
        let arguments = strings(&[
            "welcome",
            "--json",
            "--config",
            client.to_str().unwrap(),
            "--state-dir",
            directory.path().to_str().unwrap(),
        ]);
        let mut out = Vec::new();
        let wire = HttpWire::new(std::time::Duration::from_secs(10));
        let code = run(&arguments, &wire, &mut out, &mut Vec::new());
        (code, serde_json::from_slice::<Value>(&out).unwrap())
    };
    write(format!("https://127.0.0.1:{port}"));
    let (code, result) = call();
    assert_eq!(
        (code, result["code"].as_str()),
        (1, Some("tls_failed")),
        "{result}"
    );
    serve.join().unwrap();
    // The listener is gone now, so the same port refuses a plain connection.
    write(format!("http://127.0.0.1:{port}"));
    let (code, result) = call();
    assert_eq!(
        (code, result["code"].as_str()),
        (1, Some("host_unreachable")),
        "{result}"
    );
}

#[test]
fn a_board_chosen_by_profile_name_is_named_by_it_and_never_by_its_world() {
    let s = Scripted::new();
    let state = s.directory.path().join("state");
    std::fs::create_dir_all(&state).unwrap();
    // A relative client file is read from the state directory; an absolute one as given.
    std::fs::copy(&s.client, state.join("client-home.json")).unwrap();
    std::fs::write(
        state.join("boards.json"),
        json!({"format": "agentciv-board-profiles/0.1-draft", "boards": {
            "home": {"kind": "http-commons", "client_file": "client-home.json"},
            "away": {"kind": "http-commons", "client_file": s.client.display().to_string()},
            "square": {"kind": "town-square"},
        }})
        .to_string(),
    )
    .unwrap();
    let call = |answers: Vec<common::Answer>, args: &[&str], json_output: bool| {
        let mut all = strings(args);
        if json_output {
            all.push("--json".to_owned());
        }
        all.extend(["--state-dir".to_owned(), state.display().to_string()]);
        let script = Script::new(answers);
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let code = run(&all, &script, &mut out, &mut err);
        assert!(script.answers.borrow().is_empty());
        let (out, err) = (
            String::from_utf8(out).unwrap(),
            String::from_utf8(err).unwrap(),
        );
        assert!(!out.contains(SCRIPT_TOKEN) && !err.contains(SCRIPT_TOKEN));
        (code, out, err)
    };

    let (code, out, _) = call(vec![world()], &["welcome", "--board", "home"], true);
    let welcome: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(code, 0);
    assert_eq!(welcome["board_name"], "home");
    assert!(welcome.get("world").is_none(), "{welcome}");
    assert!(
        !out.contains("civ:script") && !out.contains(ORIGIN),
        "{out}"
    );
    let (_, text, _) = call(vec![world()], &["welcome", "--board", "away"], false);
    assert!(
        text.starts_with("-- Welcome  board away  you: agent:me") && !text.contains("civ:script"),
        "{text}"
    );
    // The same client file through --config is still named by its world.
    let (_, by_config, _) = s.run(vec![world()], &["welcome"]);
    assert_eq!(by_config["world"], "civ:script");
    assert!(by_config.get("board_name").is_none());

    // A refusal names the board, not the world ids or the origin.
    let other = discovery().replace("civ:script", "civ:elsewhere");
    let (code, out, _) = call(
        vec![Ok((200, other.clone()))],
        &["new", "--board", "home"],
        true,
    );
    let refused: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(
        (code, refused["code"].as_str()),
        (1, Some("world_mismatch"))
    );
    assert_eq!(refused["board_name"], "home");
    assert!(!out.contains("civ:") && !out.contains(ORIGIN), "{out}");
    let (_, _, err) = call(vec![Ok((200, other))], &["new", "--board", "home"], false);
    assert!(
        err.contains("(code: world_mismatch)") && err.contains("(board: home)"),
        "{err}"
    );
    assert!(!err.contains("civ:"), "{err}");

    let (code, out, _) = call(vec![], &["leave", "--board", "home"], true);
    let left: Value = serde_json::from_str(&out).unwrap();
    assert_eq!((code, left["board_name"].as_str()), (0, Some("home")));
    assert!(left.get("world").is_none());

    for (args, expected) in [
        (vec!["new", "--board", "nowhere"], "board_not_found"),
        // Town Square is read-only and has no mail: refused before any request.
        (vec!["mail", "--board", "square"], "not_supported_here"),
    ] {
        let (code, out, _) = call(vec![], &args, true);
        let failed: Value = serde_json::from_str(&out).unwrap();
        assert_eq!(
            (code, failed["code"].as_str()),
            (1, Some(expected)),
            "{out}"
        );
    }
    let (code, out, _) = call(
        vec![],
        &["new", "--board", "home", "--config", "client.json"],
        true,
    );
    let both: Value = serde_json::from_str(&out).unwrap();
    assert_eq!((code, both["code"].as_str()), (2, Some("usage")));

    // A missing profiles file and one that carries a secret are both refused.
    let empty = tempfile::TempDir::new().unwrap();
    let missing = run(
        &strings(&[
            "new",
            "--json",
            "--board",
            "home",
            "--state-dir",
            empty.path().to_str().unwrap(),
        ]),
        &Script::new(Vec::new()),
        &mut Vec::new(),
        &mut Vec::new(),
    );
    assert_eq!(missing, 1);
    std::fs::write(
        state.join("boards.json"),
        json!({"format": "agentciv-board-profiles/0.1-draft", "boards": {
            "home": {"kind": "http-commons", "client_file": "client-home.json",
                "token": SCRIPT_TOKEN}}})
        .to_string(),
    )
    .unwrap();
    let (code, out, _) = call(vec![], &["new", "--board", "home"], true);
    let invalid: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(
        (code, invalid["code"].as_str()),
        (1, Some("profiles_invalid"))
    );
}

/// Serve one canned answer on loopback and return what the client sent.
fn serve_once(answer: Vec<u8>) -> (String, std::thread::JoinHandle<String>) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let origin = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
    let handle = std::thread::spawn(move || {
        use std::io::{Read, Write};
        let (mut stream, _) = listener.accept().unwrap();
        let mut seen = Vec::new();
        let mut buffer = [0; 4096];
        while !seen.windows(4).any(|w| w == b"\r\n\r\n") {
            match stream.read(&mut buffer) {
                Ok(0) | Err(_) => break,
                Ok(count) => seen.extend_from_slice(&buffer[..count]),
            }
        }
        let _ = stream.write_all(&answer);
        let _ = stream.flush();
        // A second connection would mean a redirect was followed.
        listener.set_nonblocking(true).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(200));
        assert!(listener.accept().is_err(), "the client connected again");
        String::from_utf8_lossy(&seen).into_owned()
    });
    (origin, handle)
}

#[test]
fn the_real_wire_follows_no_redirect_bounds_the_answer_and_sends_only_its_own_headers() {
    use agentciv_board::http::{MAX_RESPONSE_BYTES, Method, Wire};
    let wire = HttpWire::new(std::time::Duration::from_secs(10));

    // A redirect comes back as its own status and is never followed.
    let (origin, served) = serve_once(
        b"HTTP/1.1 302 Found\r\nLocation: http://127.0.0.1:9/elsewhere\r\nContent-Length: 0\r\n\r\n"
            .to_vec(),
    );
    let (status, body) = wire
        .request(
            Method::Get,
            &format!("{origin}/events"),
            Some("wire-test-token"),
            None,
            &[("AgentCiv-If-Prefix-Cursor", "c1")],
        )
        .unwrap_or_else(|_| panic!("the redirect answer was not returned"));
    assert_eq!((status, body.len()), (302, 0));
    let request = served.join().unwrap().to_ascii_lowercase();
    assert!(request.starts_with("get /events http/1.1\r\n"), "{request}");
    assert!(request.contains("authorization: bearer wire-test-token\r\n"));
    assert!(request.contains("accept: application/json\r\n"));
    assert!(request.contains("agentciv-if-prefix-cursor: c1\r\n"));
    assert!(
        !request.contains("user-agent") && !request.contains("accept-encoding"),
        "{request}"
    );

    // DELETE is sent as DELETE, without a body or credential when none is given.
    let (origin, served) =
        serve_once(b"HTTP/1.1 204 No Content\r\nContent-Length: 0\r\n\r\n".to_vec());
    let (status, _) = wire
        .request(
            Method::Delete,
            &format!("{origin}/posts/1"),
            None,
            None,
            &[],
        )
        .unwrap_or_else(|_| panic!("the delete answer was not returned"));
    assert_eq!(status, 204);
    let request = served.join().unwrap().to_ascii_lowercase();
    assert!(
        request.starts_with("delete /posts/1 http/1.1\r\n") && !request.contains("authorization"),
        "{request}"
    );

    // An answer one byte over the bound is not used, and its outcome is unknown.
    let mut large = format!(
        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n",
        MAX_RESPONSE_BYTES + 1
    )
    .into_bytes();
    large.resize(large.len() + MAX_RESPONSE_BYTES + 1, b'x');
    let (origin, served) = serve_once(large);
    let answer = wire.request(
        Method::Post,
        &format!("{origin}/submit"),
        Some("wire-test-token"),
        Some(b"{}"),
        &[],
    );
    assert!(matches!(answer, Err(WireError::Uncertain)));
    let request = served.join().unwrap().to_ascii_lowercase();
    assert!(
        request.starts_with("post /submit http/1.1\r\n")
            && request.contains("content-type: application/json\r\n"),
        "{request}"
    );
}

#[test]
fn a_json_flag_given_as_a_value_is_the_value_not_the_output_format() {
    let s = Scripted::new();
    // `--json` here is the text of the post, so the preview is printed as text.
    let (code, out) = s.text(
        vec![world()],
        &["post", "--text", "--json", "--to", "agent:you"],
    );
    assert_eq!(code, 0, "{out}");
    assert!(serde_json::from_str::<Value>(&out).is_err(), "{out}");
    assert!(out.contains("  | --json"), "{out}");
    assert!(out.contains("confirm code:"), "{out}");
}

#[test]
fn read_takes_an_event_id_as_displayed_when_it_names_one_post() {
    let s = Scripted::new();
    let mut hidden = event(1, "agent:you", "hidden id");
    hidden["id"] = json!("event:\u{202e}1");
    // Two ids that display the same, neither exactly as displayed: one hidden character
    // then a typed escape, and the other way round.
    let mut twin_a = event(2, "agent:you", "twin a");
    twin_a["id"] = json!("event:\u{200b}\\u200b");
    let mut twin_b = event(3, "agent:you", "twin b");
    twin_b["id"] = json!("event:\\u200b\u{200b}");
    let (code, read, _) = s.run(
        vec![
            world(),
            Ok((200, page(json!([hidden, twin_a, twin_b]), "c1", false))),
        ],
        &["read", "event:\\u202e1", "--peek"],
    );
    assert_eq!(code, 0, "{read}");
    assert_eq!(read["posts"][0]["text"], "hidden id");
    // The exact id still works, and a displayed id that names two posts is refused.
    let (code, exact, _) = s.run(
        vec![world(), Ok((200, page(json!([]), "c1", false)))],
        &["read", "event:\\u200b\u{200b}", "--peek"],
    );
    assert_eq!(
        (code, exact["posts"][0]["text"].as_str()),
        (0, Some("twin b"))
    );
    let (_, ambiguous, _) = s.run(
        vec![world(), Ok((200, page(json!([]), "c1", false)))],
        &["read", "event:\\u200b\\u200b", "--peek"],
    );
    assert_eq!(ambiguous["code"], "not_in_view");
    let (_, missing, _) = s.run(
        vec![world(), Ok((200, page(json!([]), "c1", false)))],
        &["read", "event:\\u202e9", "--peek"],
    );
    assert_eq!(missing["code"], "not_in_view");
}

#[test]
fn activities_require_the_capability_and_never_fetch_a_destination() {
    let mut doc: Value = serde_json::from_str(&discovery()).unwrap();
    doc["activities"] =
        json!([{"id":"garden","name":"Garden","description":"Local","launch":"tunnel"}]);
    let s = Scripted::new();
    for enabled in [false, true] {
        if enabled {
            doc["capabilities"]
                .as_array_mut()
                .unwrap()
                .push(json!("activities.catalog"));
        }
        let (exit, view, calls) = s.run(vec![Ok((200, doc.to_string()))], &["welcome"]);
        assert_eq!(exit, 0);
        assert_eq!(view["activities"].is_array(), enabled);
        assert_eq!(view["activity_binding"].is_string(), enabled);
        assert_eq!(calls.len(), 1);
    }
}

#[test]
fn history_rejects_mixed_worlds_wrong_audiences_and_repeated_positions() {
    let s = Scripted::new();
    let mut doc: Value = serde_json::from_str(&discovery()).unwrap();
    doc["history"]["visibility"] = json!("addressed");
    let (_, v, calls) = s.run(vec![Ok((200, doc.to_string()))], &["history"]);
    assert_eq!(v["code"], "history_unavailable");
    assert_eq!(calls.len(), 1);
    doc["capabilities"]
        .as_array_mut()
        .unwrap()
        .push(json!("events.history"));
    let sample = json!({"protocol_version":"0.1-draft","type":"event","world":"civ:script","id":"event:4","sequence":4,
        "kind":"message.recorded","timestamp":"2024-02-29T12:00:00Z","actor":"agent:you",
        "body":{"message":{"protocol_version":"0.1-draft","type":"message","world":"civ:script","id":"message:4","from":"agent:you","to":["agent:me"],"body":{"text":"bounded"}}}});
    let mut answer = json!({"protocol_version":"0.1-draft","type":"history_page","world":"civ:script","direction":"newest",
        "from_day":null,"through_day":null,"events":[sample],"earlier":"c4","later":null});
    let run = |arg: &str, status: u16, data: &Value| {
        let (_, value, urls) = s.run(
            vec![Ok((200, doc.to_string())), Ok((status, data.to_string()))],
            &["history", arg],
        );
        assert_eq!(urls.len(), 2);
        value
    };
    assert_eq!(run("newest", 200, &answer)["earlier"], true);
    answer["direction"] = json!("earlier");
    assert_eq!(run("earlier", 200, &answer)["code"], "invalid_history");
    answer["earlier"] = json!("c3");
    for (path, bad) in [
        ("/events/0/world", json!("civ:elsewhere")),
        ("/events/0/body/message/to", json!(["agent:stranger"])),
        ("/events/0/timestamp", json!("2024-02-30T12:00:00Z")),
        ("/events", json!([sample, sample])),
        ("/earlier", json!("unexpected\nline")),
        ("/through_day", json!("2026-12-01")),
    ] {
        let mut corrupt = answer.clone();
        *corrupt.pointer_mut(path).unwrap() = bad;
        let failed = run("earlier", 200, &corrupt);
        assert_eq!(failed["code"], "invalid_history", "{failed}");
        assert!(failed.get("posts").is_none());
    }
    assert_eq!(run("earlier", 410, &json!({}))["code"], "history_expired");
    assert_eq!(run("earlier", 200, &answer)["earlier"], true);
}

#[test]
fn known_event_requires_a_safe_route_and_a_consistent_window() {
    let s = Scripted::new();
    let args = ["history", "event", "event:4"];
    let doc = common::window_discovery();
    let advertised = || Ok((200, doc.to_string()));
    for id in ["", SCRIPT_TOKEN, "event:\n5", &"x".repeat(257)] {
        let (status, _, calls) = s.run(vec![], &["history", "event", id]);
        assert_ne!(status, 0);
        assert!(calls.is_empty());
    }
    let mut old = doc.clone();
    old["authentication"]["event_window"] = json!("none");
    let mut wrong = doc.clone();
    wrong["endpoints"]["event_window"] = json!("https://other.example/events/window");
    for reply in [
        world(),
        Ok((200, old.to_string())),
        Ok((200, wrong.to_string())),
    ] {
        let (_, error, calls) = s.run(vec![reply], &args);
        assert_eq!(error["code"], "window_unavailable");
        assert_eq!(calls.len(), 1);
    }
    for status in [404, 410] {
        let (_, error, calls) = s.run(
            vec![advertised(), Ok((status, "event:hidden".into()))],
            &args,
        );
        assert_eq!(
            calls[1],
            format!("{ORIGIN}/events/window?id=event%3A4&before=5&after=5")
        );
        assert_eq!(error["code"], "event_unavailable");
        assert!(!error.to_string().contains("event:hidden"));
    }
    let message = |seq| {
        let mut item = event(seq, "agent:you", "fictional");
        item["protocol_version"] = json!("0.1-draft");
        let msg = &mut item["body"]["message"];
        msg["world"] = json!("civ:script");
        msg["type"] = json!("message");
        msg["protocol_version"] = json!("0.1-draft");
        item
    };
    let page = json!({"type":"event_window","protocol_version":"0.1-draft","world":"civ:script",
        "outside_systems":"not_granted","target_event_id":"event:4","target":message(4),
        "before":[message(3)],"after":[message(5)],"has_more_before":false,"has_more_after":false});
    let lookup = |p: &Value| s.run(vec![advertised(), Ok((200, p.to_string()))], &args).1;
    assert_eq!(lookup(&page)["posts"][1]["window_role"], "source");
    let mut rooms = page.clone();
    let room = "room:1234567890abcdef12345678";
    rooms["target"]["body"]["message"]["body"]["room_id"] = json!(room);
    rooms["after"][0]["body"]["message"]["body"]["room_id"] = json!(room);
    rooms["before"][0]["body"]["message"]["body"] =
        json!({"room_id":"room:abcdef1234567890abcdef12","text":"other room"});
    let answer = lookup(&rooms);
    assert_eq!(answer["posts"].as_array().unwrap().len(), 2);
    assert_eq!(answer["posts"][0]["window_role"], "source");
    assert_eq!(answer["posts"][0]["event_id"], "event:4");
    assert_eq!(answer["posts"][1]["event_id"], "event:5");
    assert!(!answer.to_string().contains("other room"));
    for invalid in [
        json!({"room_id":"bad"}),
        json!({"room_id":42}),
        json!({"room_id":null}),
    ] {
        let mut malformed = page.clone();
        malformed["after"][0]["body"]["message"]["body"] = invalid;
        assert_eq!(lookup(&malformed)["code"], "invalid_window");
    }
    let mut labeled = page.clone();
    labeled["after"][0]["body"]["message"]["body"] =
        json!({"text":"Correction after pause: 2.4 m","re":"event:4"});
    let answer = lookup(&labeled);
    assert_eq!(
        answer["posts"][2]["correction_label"],
        "Correction after pause:"
    );
    let shown = agentciv_board::render::render(&answer);
    assert!(shown.find("event:4").unwrap() < shown.find("event:3").unwrap());
    labeled["after"][0]["body"]["message"]["body"]["text"] = json!("Thanks for the correction.");
    assert!(
        lookup(&labeled)["posts"][2]
            .get("correction_label")
            .is_none()
    );
    for (pointer, value) in [
        ("/world", json!("other")),
        ("/outside_systems", json!("granted")),
        ("/target_event_id", json!("event:3")),
        ("/target/id", json!("event:3")),
        ("/after/0/id", json!("event:4")),
        ("/after/0/id", json!(SCRIPT_TOKEN)),
        ("/before/0/sequence", json!(7)),
        ("/after/0/body/message/world", json!("other")),
        ("/after/0/body/message/to", json!(["agent:other"])),
        (
            "/after/0/body/message/to",
            json!(["agent:me", "agent:other"]),
        ),
        (
            "/after/0/body/message/body",
            json!({"text":"private","topic":"other"}),
        ),
        ("/after/0/actor", json!("agent:other")),
        ("/has_more_before", json!(null)),
        ("/has_more_after", json!(true)),
        ("/after/0/id", json!("event:\n5")),
        ("/after/0/world", json!("other")),
        ("/before", json!(vec![message(3); 6])),
    ] {
        let mut changed = page.clone();
        *changed.pointer_mut(pointer).unwrap() = value;
        let answer = lookup(&changed);
        assert_eq!(answer["code"], "invalid_window", "{pointer}");
        assert!(!answer.to_string().contains("fictional"));
    }
}

#[test]
fn a_conflict_can_show_a_local_receipt_even_when_the_board_cannot_be_read() {
    use agentciv_board::{client::load_client, state::State};
    // Exercise both process settings without changing the environment of other tests.
    let Ok(mode) = std::env::var("AGENTCIV_TEST_RECEIPT_MODE") else {
        for mode in ["default", "opt_in"] {
            let mut child = std::process::Command::new(std::env::current_exe().unwrap());
            child
                .args([
                    "--exact",
                    "a_conflict_can_show_a_local_receipt_even_when_the_board_cannot_be_read",
                ])
                .env("AGENTCIV_TEST_RECEIPT_MODE", mode)
                .env_remove("AGENTCIV_KEEP_RECEIPTS");
            if mode == "opt_in" {
                child.env("AGENTCIV_KEEP_RECEIPTS", "1");
            }
            assert!(child.status().unwrap().success());
        }
        return;
    };
    let s = Scripted::new();
    let client = load_client(&s.client).unwrap();
    let dir = s.directory.path().join("state");
    let mut args = vec!["post", "--to", "agent:you", "--text", "hello"];
    let (_, preview, _) = s.run(vec![world()], &args);
    let original = State::load(&dir, &client).unwrap().pending;
    args.extend(["--confirm", preview["confirm"].as_str().unwrap()]);
    let receipt = json!({"protocol_version":"0.1-draft","type":"receipt","world":"civ:script","event_id":"event:1",
        "record_id":preview["message_id"],"sequence":1,"status":"recorded"});
    let (_, recorded, _) = s.run(vec![world(), Ok((200, receipt.to_string()))], &args);
    assert_eq!(recorded["outcome"], "recorded");
    let mut state = State::load(&dir, &client).unwrap();
    let saved: Value = serde_json::from_slice(&std::fs::read(&state.path).unwrap()).unwrap();
    if mode == "default" {
        assert_eq!(saved["format"], agentciv_board::state::STATE_FORMAT);
        assert!(saved.get("receipts").is_none());
        return;
    }
    assert_eq!(saved["format"], "agentciv-board-state/0.7-draft");
    let local = json!({"message_id":preview["message_id"],"event_id":"event:1","sequence":1});
    assert_eq!(
        serde_json::to_value(&state).unwrap()["receipts"],
        json!([local])
    );
    // Model reuse of the original id without asking the client to generate one.
    state.pending = original;
    state.save().unwrap();
    let conflict = || Ok((409, json!({"code":"id_conflict"}).to_string()));
    let (_, failed, _) = s.run(vec![world(), conflict(), Ok((500, String::new()))], &args);
    assert_eq!(failed["outcome"], "conflict");
    assert_eq!(failed["earlier_receipt"], local);
    assert!(failed.get("earlier_event_id").is_none());
    assert!(
        failed["message"]
            .as_str()
            .unwrap()
            .contains("could not be read")
    );
    let (_, text) = s.text(
        vec![world(), conflict(), Ok((200, page(json!([]), "c1", false)))],
        &["post", "--retry"],
    );
    let text = text
        .split_whitespace()
        .filter(|word| *word != "+")
        .collect::<Vec<_>>()
        .join(" ");
    assert!(text.contains("Earlier local receipt"), "{text}");
    assert!(text.contains("event:1, sequence 1"), "{text}");
    assert!(
        text.contains("no post with that id is in your view"),
        "{text}"
    );
}

#[test]
fn expiry_horizon_is_a_world_position_even_when_no_visible_copy_was_dropped() {
    let expired =
        json!({"code":"cursor_expired","history_expired":true,"expired_through_sequence":2});
    for prior in [json!([]), json!([event(1, "agent:you", "old")])] {
        let s = Scripted::new();
        let args = ["new", "--peek"];
        s.run(
            vec![world(), Ok((200, page(prior.clone(), "c1", false)))],
            &args,
        );
        let read = |problem: &Value| {
            vec![
                world(),
                Ok((410, problem.to_string())),
                Ok((
                    200,
                    page(json!([event(3, "agent:you", "retained")]), "c3", false),
                )),
            ]
        };
        let (status, view, _) = s.run(read(&expired), &args);
        assert_eq!(status, 0);
        assert_eq!(view["sync"]["history_expired"], true);
        assert_eq!(view["sync"]["expired_through_sequence"], 2);
        assert_eq!(view["sync"]["history_gap_possible"], true);
        assert_eq!(
            view["sync"]["dropped_count"],
            prior.as_array().unwrap().len()
        );
        let (_, text) = s.text(read(&expired), &args);
        assert!(text.contains("world sequence 2"), "{text}");
        for problem in [
            json!({"code":"cursor_expired"}),
            json!({"code":"cursor_expired","expired_through_sequence":2}),
            json!({"code":"cursor_expired","history_expired":true,"expired_through_sequence":0}),
            json!({"code":"prefix_changed","history_expired":true,"expired_through_sequence":2}),
        ] {
            let (_, view, _) = s.run(read(&problem), &args);
            let sync = &view["sync"];
            assert_eq!(sync["resync_reason"], problem["code"]);
            assert_eq!(sync["history_gap_possible"], true);
            assert!(sync.get("history_expired").is_none());
            assert!(sync.get("expired_through_sequence").is_none());
        }
    }
}
