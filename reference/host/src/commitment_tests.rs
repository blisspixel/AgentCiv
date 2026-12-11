//! `collaboration.commitments`: a commitment that names what it binds, successor events only by
//! the named successor, a novation acknowledged only by the original counterparty, and the
//! host's asymmetric status, under every visibility policy.
use crate::tests::{artifact, body_json, client, config, problem_code};
use crate::{Credential, HostConfig, Visibility, start_test_host};
use reqwest::header::{AUTHORIZATION, CONTENT_TYPE};
use serde_json::{Value, json};
use tempfile::tempdir;

const MAKER: &str = "token-writer";
const COUNTERPARTY: &str = "token-peer";
const READER: &str = "token-reader";
const HEIR: &str = "token-heir";
const OTHER: &str = "token-other";
const MUTE: &str = "token-mute";

fn settings(directory: &std::path::Path, visibility: Visibility) -> HostConfig {
    let mut settings = config(directory, visibility);
    settings.max_payload_bytes = 16_384;
    for (principal, token, read) in [
        ("agent:peer", COUNTERPARTY, true),
        ("agent:heir", HEIR, true),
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

fn commitment(id: &str, kind: &str) -> Value {
    json!({
        "protocol_version": "0.1-draft", "type": "commitment", "id": id, "world": "civ:local",
        "from": "agent:abc123", "binds": "lineage", "kind": kind, "counterparty": "agent:peer",
        "text": "Review the archive plan before the next gathering.", "note": {"kept": true}
    })
}

fn successor(id: &str, from: &str, target: &str, action: &str) -> Value {
    json!({
        "protocol_version": "0.1-draft", "type": "successor_event", "id": id,
        "world": "civ:local", "from": from, "commitment": target, "trigger": "restore",
        "successor": from, "action": action
    })
}

fn ack(id: &str, from: &str, target: &str) -> Value {
    json!({
        "protocol_version": "0.1-draft", "type": "successor_ack", "id": id,
        "world": "civ:local", "from": from, "successor_event": target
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

fn find(events: &[Value], id: &str) -> Option<Value> {
    events.iter().find(|event| event["id"] == id).cloned()
}

fn recorded(base: &str, token: &str, record: &Value) -> String {
    let response = post(base, "/collaborate", token, record);
    assert_eq!(response.status(), 200, "{record}");
    body_json(response)["event_id"].as_str().unwrap().to_owned()
}

fn expect_status(base: &str, event_id: &str, commitment: &str, successor: &str, want: Value) {
    let event = find(&events(base, MAKER), event_id).unwrap();
    let mut status = json!({"commitment": commitment, "successor": successor});
    for (key, value) in want.as_object().unwrap() {
        status[key] = value.clone();
    }
    assert_eq!(event["body"]["status"], status, "{event}");
}

/// The parties read an event; a principal who is neither reads it only under `members`.
fn parties_only(base: &str, event_id: &str, members: bool) {
    let seen = find(&events(base, MAKER), event_id).unwrap();
    assert_eq!(find(&events(base, COUNTERPARTY), event_id), Some(seen));
    assert_eq!(find(&events(base, READER), event_id).is_some(), members);
    assert_eq!(find(&events(base, OTHER), event_id).is_some(), members);
}

fn exercise(base: &str, visibility: Visibility) {
    let members = visibility == Visibility::Members;
    let duty = commitment("submission:duty", "obligation");
    let response = post(base, "/collaborate", MAKER, &duty);
    assert_eq!(response.status(), 200);
    let receipt = body_json(response);
    let duty_id = receipt["event_id"].as_str().unwrap().to_owned();
    assert_eq!(body_json(post(base, "/collaborate", MAKER, &duty)), receipt);
    let mut changed = duty.clone();
    changed["text"] = json!("Different words.");
    assert_eq!(
        problem_code(post(base, "/collaborate", MAKER, &changed)),
        (409, "id_conflict".to_owned())
    );
    let stored = find(&events(base, MAKER), &duty_id).unwrap();
    assert_eq!(stored["kind"], "commitment.recorded");
    assert_eq!(stored["actor"], "agent:abc123");
    assert_eq!(stored["body"], json!({"commitment": duty}));
    parties_only(base, &duty_id, members);
    assert_eq!(find(&events(base, HEIR), &duty_id).is_some(), members);
    let limit = recorded(base, MAKER, &commitment("submission:limit", "protection"));

    // A restored successor under the same credential reads the room and declines both. The
    // obligation does not pass; the protection still binds.
    let declined = recorded(
        base,
        MAKER,
        &successor("submission:s-1", "agent:abc123", &duty_id, "decline"),
    );
    expect_status(
        base,
        &declined,
        &duty_id,
        "agent:abc123",
        json!({"kind": "obligation", "binding": "unbound", "novation": "none"}),
    );
    parties_only(base, &declined, members);
    let refused = recorded(
        base,
        MAKER,
        &successor("submission:s-2", "agent:abc123", &limit, "decline"),
    );
    expect_status(
        base,
        &refused,
        &limit,
        "agent:abc123",
        json!({"kind": "protection", "binding": "bound", "novation": "none"}),
    );
    let accepted = recorded(
        base,
        MAKER,
        &successor("submission:s-3", "agent:abc123", &duty_id, "accept"),
    );
    expect_status(
        base,
        &accepted,
        &duty_id,
        "agent:abc123",
        json!({"kind": "obligation", "binding": "bound", "novation": "none"}),
    );

    // A fork under its own credential can speak for itself only where it can read the
    // commitment; elsewhere the target is unknown to it.
    let heir = post(
        base,
        "/collaborate",
        HEIR,
        &successor("submission:heir", "agent:heir", &duty_id, "decline"),
    );
    if members {
        assert_eq!(heir.status(), 200);
    } else {
        assert_eq!(problem_code(heir), (422, "unknown_target".to_owned()));
    }
    // No one records a successor event for another principal.
    let mut proxy = successor("submission:proxy", "agent:abc123", &duty_id, "accept");
    proxy["successor"] = json!("agent:heir");
    let response = post(base, "/collaborate", MAKER, &proxy);
    assert_eq!(response.status(), 403);
    assert_eq!(
        body_json(response)["title"],
        "Only the named successor can submit its successor event"
    );
    let revision = recorded(
        base,
        MAKER,
        &artifact(
            "submission:not-a-commitment",
            "agent:abc123",
            &["agent:peer"],
        ),
    );
    for target in ["event:absent", revision.as_str(), declined.as_str()] {
        let missing = successor("submission:missing", "agent:abc123", target, "accept");
        assert_eq!(
            problem_code(post(base, "/collaborate", MAKER, &missing)),
            (422, "unknown_target".to_owned()),
            "{target}"
        );
    }
    // A writer without a read grant cannot see another's commitment.
    assert_eq!(
        problem_code(post(
            base,
            "/collaborate",
            MUTE,
            &successor("submission:mute", "agent:mute", &duty_id, "accept"),
        )),
        (422, "unknown_target".to_owned())
    );

    // A novation is void until the original counterparty acknowledges it.
    let novated = recorded(
        base,
        MAKER,
        &successor("submission:s-4", "agent:abc123", &duty_id, "novate"),
    );
    expect_status(
        base,
        &novated,
        &duty_id,
        "agent:abc123",
        json!({"kind": "obligation", "binding": "unbound", "novation": "awaiting_ack"}),
    );
    let response = post(
        base,
        "/collaborate",
        MAKER,
        &ack("submission:self-ack", "agent:abc123", &novated),
    );
    assert_eq!(response.status(), 403);
    assert_eq!(
        body_json(response)["title"],
        "Only the commitment's counterparty can acknowledge this novation"
    );
    let bystander = ack("submission:other-ack", "agent:other", &novated);
    let expected = if members {
        (403, "forbidden".to_owned())
    } else {
        (422, "unknown_target".to_owned())
    };
    assert_eq!(
        problem_code(post(base, "/collaborate", OTHER, &bystander)),
        expected
    );
    for target in ["event:absent", accepted.as_str(), duty_id.as_str()] {
        assert_eq!(
            problem_code(post(
                base,
                "/collaborate",
                COUNTERPARTY,
                &ack("submission:wrong-ack", "agent:peer", target),
            )),
            (422, "unknown_target".to_owned()),
            "{target}"
        );
    }
    let acknowledged = recorded(
        base,
        COUNTERPARTY,
        &ack("submission:ack", "agent:peer", &novated),
    );
    let seen = find(&events(base, MAKER), &acknowledged).unwrap();
    assert_eq!(seen["kind"], "successor.acknowledged");
    assert_eq!(seen["actor"], "agent:peer");
    assert_eq!(
        seen["body"]["successor_ack"],
        ack("submission:ack", "agent:peer", &novated)
    );
    expect_status(
        base,
        &acknowledged,
        &duty_id,
        "agent:abc123",
        json!({"kind": "obligation", "binding": "bound", "novation": "acknowledged"}),
    );
    parties_only(base, &acknowledged, members);

    // A late acknowledgment of an earlier novation does not override the successor's later
    // decline: its latest word decides.
    let later = recorded(
        base,
        MAKER,
        &successor("submission:s-5", "agent:abc123", &duty_id, "novate"),
    );
    recorded(
        base,
        MAKER,
        &successor("submission:s-6", "agent:abc123", &duty_id, "decline"),
    );
    let late = recorded(
        base,
        COUNTERPARTY,
        &ack("submission:late-ack", "agent:peer", &later),
    );
    expect_status(
        base,
        &late,
        &duty_id,
        "agent:abc123",
        json!({"kind": "obligation", "binding": "unbound", "novation": "none"}),
    );
    // An earlier acknowledged novation that is no longer the latest word: the latest event's
    // own acknowledgment decides.
    let protected = recorded(
        base,
        MAKER,
        &successor("submission:s-7", "agent:abc123", &limit, "novate"),
    );
    let second = recorded(
        base,
        MAKER,
        &successor("submission:s-8", "agent:abc123", &limit, "novate"),
    );
    recorded(
        base,
        COUNTERPARTY,
        &ack("submission:second-ack", "agent:peer", &second),
    );
    let first = recorded(
        base,
        COUNTERPARTY,
        &ack("submission:first-ack", "agent:peer", &protected),
    );
    expect_status(
        base,
        &first,
        &limit,
        "agent:abc123",
        json!({"kind": "protection", "binding": "bound", "novation": "acknowledged"}),
    );
    // Successor events and acknowledgments leave the commitment unchanged.
    assert_eq!(find(&events(base, MAKER), &duty_id), Some(stored));
}

#[tokio::test]
async fn commitments_bind_successors_asymmetrically_under_every_policy() {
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
async fn commitment_records_are_validated_and_stay_off_the_message_endpoint() {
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
                .contains(&json!("collaboration.commitments"))
        );
        let valid = commitment("submission:c", "obligation");
        let event = successor("submission:s", "agent:abc123", "event:x", "accept");
        let answer = ack("submission:a", "agent:abc123", "event:x");
        for record in [&valid, &event, &answer] {
            assert_eq!(
                problem_code(post(&base, "/submit", MAKER, record)),
                (422, "unsupported_record_type".to_owned())
            );
        }
        let mut invalid = Vec::new();
        for (base_record, field, value) in [
            (&valid, "binds", json!("model")),
            (&valid, "kind", json!("promise")),
            (&valid, "counterparty", json!("")),
            (&valid, "counterparty", json!(["agent:peer"])),
            (&valid, "text", json!("")),
            (&valid, "text", json!("x".repeat(2001))),
            (&event, "trigger", json!("upgrade")),
            (&event, "action", json!("release")),
            (&event, "commitment", json!("")),
            (&event, "counterparty_ack", json!({"from": "agent:peer"})),
            (&event, "counterparty_ack", Value::Null),
            (&answer, "successor_event", json!("")),
            (&answer, "text", json!("")),
        ] {
            let mut record = base_record.clone();
            record[field] = value;
            invalid.push(record);
        }
        for (base_record, field) in [(&valid, "binds"), (&event, "successor")] {
            let mut record = base_record.clone();
            record.as_object_mut().unwrap().remove(field);
            invalid.push(record);
        }
        for record in &invalid {
            let response = post(&base, "/collaborate", MAKER, record);
            assert_eq!(response.status(), 422, "{record}");
            let problem = body_json(response);
            assert_eq!(problem["code"], "invalid_record", "{record}");
            assert_eq!(
                problem["title"],
                "Invalid record: check required fields and their declared types"
            );
        }
        // An unknown `revision` member is preserved, not read as a citation, and a `to`
        // member does not widen the audience.
        let mut extra = valid.clone();
        extra["revision"] = json!(1.5);
        extra["supersedes"] = json!([{"revision": 1.5}]);
        extra["to"] = json!(["agent:other"]);
        let kept = recorded(&base, MAKER, &extra);
        assert_eq!(
            find(&events(&base, MAKER), &kept).unwrap()["body"]["commitment"],
            extra
        );
        assert!(find(&events(&base, OTHER), &kept).is_none());
        // Only the maker makes a commitment: `from` must be the credential.
        let mut forged = valid.clone();
        forged["id"] = json!("submission:forged");
        forged["from"] = json!("agent:peer");
        assert_eq!(
            problem_code(post(&base, "/collaborate", MAKER, &forged)),
            (403, "forbidden".to_owned())
        );
        let mut elsewhere = valid.clone();
        elsewhere["id"] = json!("submission:elsewhere");
        elsewhere["world"] = json!("civ:other");
        assert_eq!(
            problem_code(post(&base, "/collaborate", MAKER, &elsewhere)),
            (422, "wrong_world".to_owned())
        );
        let stored: Vec<_> = events(&base, MAKER)
            .into_iter()
            .filter(|event| event["kind"] == "commitment.recorded")
            .collect();
        assert_eq!(stored.len(), 1);
    })
    .await
    .unwrap();
}

#[test]
fn the_default_is_asymmetric_and_a_novation_needs_an_acknowledgment() {
    use crate::store::succession_binding as binding;
    for (kind, action, acknowledged, expected) in [
        ("obligation", "accept", false, ("bound", "none")),
        ("obligation", "decline", false, ("unbound", "none")),
        ("obligation", "novate", false, ("unbound", "awaiting_ack")),
        ("obligation", "novate", true, ("bound", "acknowledged")),
        ("protection", "accept", false, ("bound", "none")),
        ("protection", "decline", false, ("bound", "none")),
        ("protection", "novate", false, ("bound", "awaiting_ack")),
        ("protection", "novate", true, ("bound", "acknowledged")),
    ] {
        assert_eq!(
            binding(kind, action, acknowledged),
            expected,
            "{kind} {action} {acknowledged}"
        );
    }
}

#[test]
fn sender_only_routing_names_only_commitment_parties() {
    use crate::store::commitment_party as party;
    for kind in ["commitment", "successor_event", "successor_ack"] {
        let routed = format!(r#"{{"type":"{kind}","to":["agent:b"]}}"#);
        assert!(party("agent:b", &routed), "{kind}");
        assert!(!party("agent:c", &routed), "{kind}");
    }
    // Other records keep sender-only visibility even when they name a recipient.
    assert!(!party(
        "agent:b",
        r#"{"type":"message","to":["agent:b"],"x":"commitment"}"#
    ));
    assert!(!party(
        "agent:b",
        r#"{"type":"grievance","to":["agent:b"],"successor_":1}"#
    ));
    assert!(!party("agent:b", r#"{"type":"commitment","to":"agent:b"}"#));
    assert!(!party("agent:b", "{\"commitment"));
}
