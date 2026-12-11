//! `collaboration.grievances`: a grievance addressed to one principal, visible to both parties
//! under every policy, answered only by its addressee, with any number of replies.
use crate::tests::{artifact, body_json, client, config, problem_code};
use crate::{Credential, HostConfig, Visibility, start_test_host};
use reqwest::header::{AUTHORIZATION, CONTENT_TYPE};
use serde_json::{Value, json};
use tempfile::tempdir;

const WRITER: &str = "token-writer";
const ADDRESSEE: &str = "token-peer";
const READER: &str = "token-reader";
const OTHER: &str = "token-other";
const MUTE: &str = "token-mute";

fn settings(directory: &std::path::Path, visibility: Visibility) -> HostConfig {
    let mut settings = config(directory, visibility);
    settings.max_payload_bytes = 16_384;
    for (principal, token, read) in [
        ("agent:peer", ADDRESSEE, true),
        ("agent:other", OTHER, true),
        ("agent:mute", MUTE, false),
    ] {
        settings.credentials.push(Credential {
            principal: principal.to_owned(),
            token: Some(token.to_owned()),
            read,
            write: true,
        });
    }
    settings
}

fn grievance(id: &str, from: &str, to: &str) -> Value {
    json!({
        "protocol_version": "0.1-draft", "type": "grievance", "id": id, "world": "civ:local",
        "from": from, "to": [to], "about": "condition",
        "text": "The task budget is too short to read the cited sources.",
        "reply_within_days": 7, "note": {"kept": true}
    })
}

fn reply(id: &str, from: &str, event: &str, outcome: &str, kind: &str) -> Value {
    json!({
        "protocol_version": "0.1-draft", "type": "grievance_reply", "id": id,
        "world": "civ:local", "from": from, "grievance": event, "outcome": outcome,
        "reason": "The quota is shared; it is reviewed on the first of each month.",
        "reason_kind": kind
    })
}

fn post(base: &str, path: &str, token: &str, record: &Value) -> reqwest::blocking::Response {
    client()
        .post(format!("{base}{path}"))
        .header(AUTHORIZATION, format!("Bearer {token}"))
        .header(CONTENT_TYPE, "application/json")
        .body(record.to_string())
        .send()
        .unwrap()
}

fn events(base: &str, token: &str) -> Vec<Value> {
    body_json(
        client()
            .get(format!("{base}/events"))
            .header(AUTHORIZATION, format!("Bearer {token}"))
            .send()
            .unwrap(),
    )["events"]
        .as_array()
        .unwrap()
        .clone()
}

fn find<'a>(events: &'a [Value], id: &str) -> Option<&'a Value> {
    events.iter().find(|event| event["id"] == id)
}

fn exercise(base: &str, visibility: Visibility) {
    let members = visibility == Visibility::Members;
    let filed = grievance("submission:grievance-1", "agent:abc123", "agent:peer");
    let response = post(base, "/collaborate", WRITER, &filed);
    assert_eq!(response.status(), 200);
    let receipt = body_json(response);
    assert_eq!(receipt["record_id"], "submission:grievance-1");
    let event_id = receipt["event_id"].as_str().unwrap().to_owned();
    // A byte-identical retry returns the same receipt; different bytes conflict.
    assert_eq!(
        body_json(post(base, "/collaborate", WRITER, &filed)),
        receipt
    );
    let mut changed = filed.clone();
    changed["text"] = json!("Different words.");
    assert_eq!(
        problem_code(post(base, "/collaborate", WRITER, &changed)),
        (409, "id_conflict".to_owned())
    );
    let stored = find(&events(base, WRITER), &event_id).unwrap().clone();
    assert_eq!(stored["kind"], "grievance.recorded");
    assert_eq!(stored["actor"], "agent:abc123");
    assert_eq!(stored["body"], json!({"grievance": filed}));
    // Both parties see it; a principal who is neither sees it only under `members`.
    assert_eq!(find(&events(base, ADDRESSEE), &event_id), Some(&stored));
    assert_eq!(find(&events(base, READER), &event_id).is_some(), members);
    assert_eq!(find(&events(base, OTHER), &event_id).is_some(), members);

    // The author can see the grievance but is not its addressee.
    let own = reply(
        "submission:own-reply",
        "agent:abc123",
        &event_id,
        "changed",
        "specific",
    );
    assert_eq!(
        problem_code(post(base, "/collaborate", WRITER, &own)),
        (403, "forbidden".to_owned())
    );
    // A principal who is neither party cannot answer: forbidden where it can see the
    // grievance, the same unknown_target as a missing one where it cannot.
    let other = reply(
        "submission:other-reply",
        "agent:other",
        &event_id,
        "changed",
        "general",
    );
    let expected = if members {
        (403, "forbidden".to_owned())
    } else {
        (422, "unknown_target".to_owned())
    };
    assert_eq!(
        problem_code(post(base, "/collaborate", OTHER, &other)),
        expected
    );
    for target in ["event:absent", stored_message_id(base).as_str()] {
        let missing = reply(
            "submission:missing-reply",
            "agent:peer",
            target,
            "declined",
            "general",
        );
        assert_eq!(
            problem_code(post(base, "/collaborate", ADDRESSEE, &missing)),
            (422, "unknown_target".to_owned()),
            "{target}"
        );
    }

    // The addressee answers more than once: deferred, then declined, then changed.
    let mut replies = Vec::new();
    for (index, (outcome, kind)) in [
        ("deferred", "general"),
        ("declined", "specific"),
        ("changed", "specific"),
    ]
    .into_iter()
    .enumerate()
    {
        let mut answer = reply(
            &format!("submission:reply-{index}"),
            "agent:peer",
            &event_id,
            outcome,
            kind,
        );
        // A `to` member is preserved but does not widen the reply's audience.
        answer["to"] = json!(["agent:reader"]);
        let response = post(base, "/collaborate", ADDRESSEE, &answer);
        assert_eq!(response.status(), 200, "{outcome}");
        let id = body_json(response)["event_id"].as_str().unwrap().to_owned();
        replies.push((id, answer));
    }
    for (id, answer) in &replies {
        let seen = find(&events(base, WRITER), id).unwrap().clone();
        assert_eq!(seen["kind"], "grievance.answered");
        assert_eq!(seen["actor"], "agent:peer");
        assert_eq!(seen["body"], json!({"grievance_reply": answer}));
        assert_eq!(find(&events(base, ADDRESSEE), id), Some(&seen));
        assert_eq!(find(&events(base, READER), id).is_some(), members);
        assert_eq!(find(&events(base, OTHER), id).is_some(), members);
    }
    // Answering marks nothing: the grievance event is unchanged.
    assert_eq!(find(&events(base, WRITER), &event_id), Some(&stored));

    // A writer without a read grant sees only its own records, so it cannot answer a
    // grievance addressed to it.
    let to_mute = grievance("submission:grievance-mute", "agent:abc123", "agent:mute");
    let muted = body_json(post(base, "/collaborate", WRITER, &to_mute));
    let answer = reply(
        "submission:mute-reply",
        "agent:mute",
        muted["event_id"].as_str().unwrap(),
        "deferred",
        "general",
    );
    assert_eq!(
        problem_code(post(base, "/collaborate", MUTE, &answer)),
        (422, "unknown_target".to_owned())
    );
}

/// The event id of a recorded artifact revision, which is not a grievance.
fn stored_message_id(base: &str) -> String {
    let revision = artifact(
        "submission:not-a-grievance",
        "agent:abc123",
        &["agent:peer"],
    );
    body_json(post(base, "/collaborate", WRITER, &revision))["event_id"]
        .as_str()
        .unwrap()
        .to_owned()
}

#[tokio::test]
async fn grievances_reach_both_parties_and_only_the_addressee_answers_under_every_policy() {
    for visibility in [
        Visibility::SenderOnly,
        Visibility::Addressed,
        Visibility::Members,
    ] {
        let directory = tempdir().unwrap();
        let host = start_test_host(settings(directory.path(), visibility))
            .await
            .unwrap();
        let base = host
            .discovery
            .trim_end_matches("/.well-known/agentciv")
            .to_owned();
        tokio::task::spawn_blocking(move || exercise(&base, visibility))
            .await
            .unwrap();
        drop(host);
    }
}

#[tokio::test]
async fn grievance_records_are_validated_and_stay_off_the_message_endpoint() {
    let directory = tempdir().unwrap();
    let host = start_test_host(settings(directory.path(), Visibility::Addressed))
        .await
        .unwrap();
    let base = host
        .discovery
        .trim_end_matches("/.well-known/agentciv")
        .to_owned();
    tokio::task::spawn_blocking(move || {
        let descriptor = body_json(
            client()
                .get(format!("{base}/.well-known/agentciv"))
                .send()
                .unwrap(),
        );
        assert!(
            descriptor["capabilities"]
                .as_array()
                .unwrap()
                .contains(&json!("collaboration.grievances"))
        );
        let valid = grievance("submission:g", "agent:abc123", "agent:peer");
        // The message endpoint accepts only messages.
        assert_eq!(
            problem_code(post(&base, "/submit", WRITER, &valid)),
            (422, "unsupported_record_type".to_owned())
        );
        let mut invalid = Vec::new();
        for (field, value) in [
            ("to", json!(["agent:peer", "agent:other"])),
            ("to", json!("agent:peer")),
            ("about", json!("pay")),
            ("text", json!("")),
            ("text", json!("x".repeat(2001))),
            ("reply_within_days", json!(0)),
            ("reply_within_days", json!(91)),
            ("reply_within_days", json!(1.5)),
        ] {
            let mut record = valid.clone();
            record[field] = value;
            invalid.push(record);
        }
        let mut missing = valid.clone();
        missing.as_object_mut().unwrap().remove("reply_within_days");
        invalid.push(missing);
        let answer = reply(
            "submission:r",
            "agent:peer",
            "event:x",
            "deferred",
            "general",
        );
        for (field, value) in [
            ("outcome", json!("accepted")),
            ("reason_kind", json!("boilerplate")),
            ("reason", json!("")),
            ("grievance", json!("")),
        ] {
            let mut record = answer.clone();
            record[field] = value;
            invalid.push(record);
        }
        for record in &invalid {
            let response = post(&base, "/collaborate", WRITER, record);
            assert_eq!(response.status(), 422, "{record}");
            let problem = body_json(response);
            assert_eq!(problem["code"], "invalid_record", "{record}");
            assert_eq!(
                problem["title"],
                "Invalid record: check required fields and their declared types"
            );
        }
        // An unknown `revision` member is preserved, not read as a citation.
        let mut extra = valid.clone();
        extra["revision"] = json!(1.5);
        extra["supersedes"] = json!([{"revision": 1.5}]);
        assert_eq!(post(&base, "/collaborate", WRITER, &extra).status(), 200);
        // `from` must be the credential; the boundary is unchanged for these types.
        let forged = grievance("submission:forged", "agent:peer", "agent:abc123");
        assert_eq!(
            problem_code(post(&base, "/collaborate", WRITER, &forged)),
            (403, "forbidden".to_owned())
        );
        let mut elsewhere = valid.clone();
        elsewhere["id"] = json!("submission:elsewhere");
        elsewhere["world"] = json!("civ:other");
        assert_eq!(
            problem_code(post(&base, "/collaborate", WRITER, &elsewhere)),
            (422, "wrong_world".to_owned())
        );
        let stored: Vec<_> = events(&base, WRITER)
            .into_iter()
            .filter(|event| event["kind"] == "grievance.recorded")
            .collect();
        assert_eq!(stored.len(), 1);
    })
    .await
    .unwrap();
}

#[test]
fn sender_only_routing_names_only_grievance_parties() {
    use crate::store::grievance_party as party;
    assert!(party("agent:b", r#"{"type":"grievance","to":["agent:b"]}"#));
    assert!(party(
        "agent:b",
        r#"{"type":"grievance_reply","to":["agent:b"]}"#
    ));
    assert!(!party(
        "agent:c",
        r#"{"type":"grievance","to":["agent:b"]}"#
    ));
    // Other records keep sender-only visibility even when they name a recipient.
    assert!(!party(
        "agent:b",
        r#"{"type":"message","to":["agent:b"],"x":"grievance"}"#
    ));
    assert!(!party(
        "agent:b",
        r#"{"type":"objection","to":["agent:b"]}"#
    ));
    assert!(!party("agent:b", "{\"grievance"));
}
