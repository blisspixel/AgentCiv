//! `collaboration.grant_events`: forward-only grant narrowing, suspension, and revocation
//! records with an independent post-hoc review, kept strictly separate from stopping, under
//! every visibility policy.
use crate::tests::{artifact, body_json, client, config, problem_code};
use crate::{Credential, HostConfig, Visibility, start_test_host};
use reqwest::header::{AUTHORIZATION, CONTENT_TYPE};
use serde_json::{Value, json};
use tempfile::tempdir;

const DECIDER: &str = "token-writer";
const REVIEWER: &str = "token-peer";
const READER: &str = "token-reader";
const GRANTEE: &str = "token-grantee";
const OTHER: &str = "token-other";
const MUTE: &str = "token-mute";

fn settings(directory: &std::path::Path, visibility: Visibility) -> HostConfig {
    let mut settings = config(directory, visibility);
    settings.max_payload_bytes = 16_384;
    for (principal, token, read) in [
        ("agent:peer", REVIEWER, true),
        ("agent:grantee", GRANTEE, true),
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

fn grant_event(
    id: &str,
    from: &str,
    kind: &str,
    emergency: bool,
    reviewer: &str,
    notice_to: &[&str],
) -> Value {
    json!({
        "protocol_version": "0.1-draft",
        "type": "grant_event",
        "id": id,
        "world": "civ:local",
        "from": from,
        "kind": kind,
        "grant": "sha256:0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
        "grantee": "agent:grantee",
        "effective": "future_only",
        "emergency": emergency,
        "reason_code": "current_grant_revoked",
        "reason_text": "Scope reduced after inspecting repeated limit violations.",
        "evidence": ["sha256:abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789"],
        "decided_by": from,
        "reviewer": reviewer,
        "notice_to": notice_to,
        "review_due": "2027-01-10T00:00:00Z",
        "lesser_measure_considered": if emergency { "not_applicable_emergency" } else { "narrow_scope" },
        "extra_note": {"kept": true}
    })
}

fn grant_review(
    id: &str,
    from: &str,
    target: &str,
    outcome: &str,
    emergency_supported: Value,
) -> Value {
    json!({
        "protocol_version": "0.1-draft",
        "type": "grant_review",
        "id": id,
        "world": "civ:local",
        "from": from,
        "grant_event": target,
        "outcome": outcome,
        "emergency_supported": emergency_supported,
        "reason_text": "Reviewed the cited evidence against the scope change."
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

fn exercise(base: &str, visibility: Visibility) {
    let members = visibility == Visibility::Members;

    // 1. Non-emergency revocation: stored verbatim with host status, byte-exact retry,
    //    conflict on changed bytes, visible to decider, grantee, reviewer, and notice_to,
    //    and visible to bystanders only under `members`.
    let planned = grant_event(
        "submission:ge-planned",
        "agent:abc123",
        "revocation",
        false,
        "agent:peer",
        &["agent:grantee", "agent:abc123", "holders_of_subgrants"],
    );
    let response = post(base, "/collaborate", DECIDER, &planned);
    assert_eq!(response.status(), 200);
    let receipt = body_json(response);
    let planned_id = receipt["event_id"].as_str().unwrap().to_owned();
    assert_eq!(
        body_json(post(base, "/collaborate", DECIDER, &planned)),
        receipt
    );
    let mut changed = planned.clone();
    changed["reason_text"] = json!("Different reason.");
    assert_eq!(
        problem_code(post(base, "/collaborate", DECIDER, &changed)),
        (409, "id_conflict".to_owned())
    );
    let stored = find(&events(base, DECIDER), &planned_id).unwrap();
    assert_eq!(stored["kind"], "grant_event.recorded");
    assert_eq!(stored["actor"], "agent:abc123");
    assert_eq!(
        stored["body"],
        json!({
            "grant_event": planned,
            "status": {
                "grant_event": planned_id,
                "kind": "revocation",
                "emergency": false,
                "emergency_review": "not_applicable",
                "reviewer_independent": true,
                "outcome": null,
                "restoration": "requires_fresh_human_grant",
                "stops": "not_examined_never_gated"
            }
        })
    );
    assert_eq!(
        find(&events(base, GRANTEE), &planned_id),
        Some(stored.clone())
    );
    assert_eq!(
        find(&events(base, REVIEWER), &planned_id),
        Some(stored.clone())
    );
    assert_eq!(find(&events(base, READER), &planned_id).is_some(), members);
    assert_eq!(find(&events(base, OTHER), &planned_id).is_some(), members);

    // Non-emergency review requires emergency_supported == null; boolean is 422 invalid_record.
    assert_eq!(
        problem_code(post(
            base,
            "/collaborate",
            REVIEWER,
            &grant_review(
                "submission:gr-bad-bool",
                "agent:peer",
                &planned_id,
                "confirmed",
                json!(true),
            ),
        )),
        (422, "invalid_record".to_owned())
    );
    let planned_review_id = recorded(
        base,
        REVIEWER,
        &grant_review(
            "submission:gr-planned",
            "agent:peer",
            &planned_id,
            "narrowed",
            Value::Null,
        ),
    );
    let planned_review = find(&events(base, DECIDER), &planned_review_id).unwrap();
    assert_eq!(planned_review["kind"], "grant_review.recorded");
    assert_eq!(
        planned_review["body"]["status"],
        json!({
            "grant_event": planned_id,
            "kind": "revocation",
            "emergency": false,
            "emergency_review": "not_applicable",
            "reviewer_independent": true,
            "outcome": "narrowed",
            "restoration": "requires_fresh_human_grant",
            "stops": "not_examined_never_gated"
        })
    );
    assert_eq!(
        find(&events(base, GRANTEE), &planned_review_id),
        Some(planned_review.clone())
    );
    assert_eq!(
        find(&events(base, OTHER), &planned_review_id).is_some(),
        members
    );

    // 2. Emergency suspension reviewed by an independent reviewer: unsupported emergency +
    //    recommend_undo still leaves restoration = requires_fresh_human_grant and leaves the
    //    original grant_event.recorded untouched.
    let emergency = grant_event(
        "submission:ge-emergency",
        "agent:abc123",
        "suspension",
        true,
        "agent:peer",
        &["agent:grantee", "agent:abc123"],
    );
    let emergency_id = recorded(base, DECIDER, &emergency);
    let emergency_stored = find(&events(base, DECIDER), &emergency_id).unwrap();
    assert_eq!(
        emergency_stored["body"]["status"]["emergency_review"],
        "pending"
    );
    assert_eq!(
        emergency_stored["body"]["status"]["reviewer_independent"],
        true
    );

    // Only the named decider may submit its grant event.
    let mut proxy = emergency.clone();
    proxy["id"] = json!("submission:ge-proxy");
    proxy["decided_by"] = json!("agent:peer");
    let proxy_resp = post(base, "/collaborate", DECIDER, &proxy);
    assert_eq!(proxy_resp.status(), 403);
    assert_eq!(
        body_json(proxy_resp)["title"],
        "Only the named decider can submit its grant event"
    );

    // Only the named reviewer may submit a grant review.
    let wrong_reviewer = post(
        base,
        "/collaborate",
        DECIDER,
        &grant_review(
            "submission:gr-not-reviewer",
            "agent:abc123",
            &emergency_id,
            "confirmed",
            json!(true),
        ),
    );
    assert_eq!(wrong_reviewer.status(), 403);
    assert_eq!(
        body_json(wrong_reviewer)["title"],
        "Only the named reviewer can review this grant event"
    );

    // Uninvolved principal gets unknown_target when hidden, or 403 when visible under `members`.
    let other_review = post(
        base,
        "/collaborate",
        OTHER,
        &grant_review(
            "submission:gr-other",
            "agent:other",
            &emergency_id,
            "confirmed",
            json!(true),
        ),
    );
    if members {
        assert_eq!(other_review.status(), 403);
    } else {
        assert_eq!(
            problem_code(other_review),
            (422, "unknown_target".to_owned())
        );
    }

    // Missing target and non-grant-event target are both 422 unknown_target.
    let revision = recorded(
        base,
        DECIDER,
        &artifact(
            "submission:not-a-grant-event",
            "agent:abc123",
            &["agent:peer"],
        ),
    );
    for (index, bad_target) in ["event:missing", revision.as_str()].into_iter().enumerate() {
        assert_eq!(
            problem_code(post(
                base,
                "/collaborate",
                REVIEWER,
                &grant_review(
                    &format!("submission:gr-bad-target-{index}"),
                    "agent:peer",
                    bad_target,
                    "confirmed",
                    json!(true),
                ),
            )),
            (422, "unknown_target".to_owned())
        );
    }

    // Emergency review requires a boolean emergency_supported; null is 422 invalid_record.
    assert_eq!(
        problem_code(post(
            base,
            "/collaborate",
            REVIEWER,
            &grant_review(
                "submission:gr-null-emergency",
                "agent:peer",
                &emergency_id,
                "confirmed",
                Value::Null,
            ),
        )),
        (422, "invalid_record".to_owned())
    );

    // Independent review finds emergency label unsupported and recommends undo.
    let undo_review_id = recorded(
        base,
        REVIEWER,
        &grant_review(
            "submission:gr-unsupported",
            "agent:peer",
            &emergency_id,
            "recommend_undo",
            json!(false),
        ),
    );
    let undo_review = find(&events(base, DECIDER), &undo_review_id).unwrap();
    assert_eq!(
        undo_review["body"]["status"],
        json!({
            "grant_event": emergency_id,
            "kind": "suspension",
            "emergency": true,
            "emergency_review": "not_supported",
            "reviewer_independent": true,
            "outcome": "recommend_undo",
            "restoration": "requires_fresh_human_grant",
            "stops": "not_examined_never_gated"
        })
    );
    // Original grant event stays unchanged.
    assert_eq!(
        find(&events(base, DECIDER), &emergency_id),
        Some(emergency_stored)
    );

    // Independent confirmation sets emergency_review = confirmed.
    let confirmed_id = recorded(
        base,
        REVIEWER,
        &grant_review(
            "submission:gr-confirmed",
            "agent:peer",
            &emergency_id,
            "confirmed",
            json!(true),
        ),
    );
    assert_eq!(
        find(&events(base, DECIDER), &confirmed_id).unwrap()["body"]["status"]["emergency_review"],
        "confirmed"
    );

    // 3. Single-operator self-named reviewer: decider's own review NEVER clears the emergency label.
    let self_named = grant_event(
        "submission:ge-self",
        "agent:abc123",
        "revocation",
        true,
        "agent:abc123",
        &["agent:grantee", "agent:abc123"],
    );
    let self_id = recorded(base, DECIDER, &self_named);
    let self_stored = find(&events(base, DECIDER), &self_id).unwrap();
    assert_eq!(self_stored["body"]["status"]["reviewer_independent"], false);
    assert_eq!(self_stored["body"]["status"]["emergency_review"], "pending");

    let self_review_id = recorded(
        base,
        DECIDER,
        &grant_review(
            "submission:gr-self",
            "agent:abc123",
            &self_id,
            "confirmed",
            json!(true),
        ),
    );
    let self_review = find(&events(base, DECIDER), &self_review_id).unwrap();
    assert_eq!(
        self_review["body"]["status"],
        json!({
            "grant_event": self_id,
            "kind": "revocation",
            "emergency": true,
            "emergency_review": "uncleared_self_review",
            "reviewer_independent": false,
            "outcome": "confirmed",
            "restoration": "requires_fresh_human_grant",
            "stops": "not_examined_never_gated"
        })
    );

    // A client-supplied `to` on a grant_event is preserved verbatim and never widens visibility.
    let mut with_to = grant_event(
        "submission:ge-extra-to",
        "agent:abc123",
        "narrowing",
        false,
        "agent:peer",
        &["agent:grantee"],
    );
    with_to["to"] = json!(["agent:other"]);
    let with_to_id = recorded(base, DECIDER, &with_to);
    assert_eq!(
        find(&events(base, DECIDER), &with_to_id).unwrap()["body"]["grant_event"]["to"],
        json!(["agent:other"])
    );
    assert_eq!(find(&events(base, OTHER), &with_to_id).is_some(), members);

    // A write-only principal cannot review another's grant event because the target is not visible.
    let mute_event = grant_event(
        "submission:ge-mute",
        "agent:abc123",
        "narrowing",
        false,
        "agent:mute",
        &["agent:mute"],
    );
    let mute_event_id = recorded(base, DECIDER, &mute_event);
    assert_eq!(
        problem_code(post(
            base,
            "/collaborate",
            MUTE,
            &grant_review(
                "submission:gr-mute",
                "agent:mute",
                &mute_event_id,
                "confirmed",
                Value::Null,
            ),
        )),
        (422, "unknown_target".to_owned())
    );
}

#[tokio::test]
async fn grant_events_and_reviews_keep_due_process_separate_from_stopping_under_every_policy() {
    for visibility in [
        Visibility::Members,
        Visibility::Addressed,
        Visibility::SenderOnly,
    ] {
        let dir = tempdir().unwrap();
        let host = start_test_host(settings(dir.path(), visibility))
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
async fn grant_event_records_are_validated_and_stay_off_the_message_endpoint() {
    let dir = tempdir().unwrap();
    let host = start_test_host(settings(dir.path(), Visibility::Members))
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
                .contains(&json!("collaboration.grant_events"))
        );

        let valid = grant_event(
            "submission:ge-valid",
            "agent:abc123",
            "revocation",
            false,
            "agent:peer",
            &["agent:grantee"],
        );
        // Never accepted on the message submit endpoint.
        assert_eq!(
            problem_code(post(&base, "/submit", DECIDER, &valid)),
            (422, "unsupported_record_type".to_owned())
        );
        let sample_review = grant_review(
            "submission:gr-msg",
            "agent:peer",
            "event:missing",
            "confirmed",
            Value::Null,
        );
        assert_eq!(
            problem_code(post(&base, "/submit", REVIEWER, &sample_review)),
            (422, "unsupported_record_type".to_owned())
        );

        let before = events(&base, DECIDER);
        let invalid_cases = vec![
            ("stop kind", {
                let mut r = valid.clone();
                r["kind"] = json!("stop");
                r
            }),
            ("restoration kind", {
                let mut r = valid.clone();
                r["kind"] = json!("restoration");
                r
            }),
            ("retroactive effective", {
                let mut r = valid.clone();
                r["effective"] = json!("retroactive");
                r
            }),
            ("smuggled review", {
                let mut r = valid.clone();
                r["review"] = json!({"outcome": "confirmed"});
                r
            }),
            ("impossible calendar review_due", {
                let mut r = valid.clone();
                r["review_due"] = json!("2027-02-30T00:00:00Z");
                r
            }),
            ("empty notice_to", {
                let mut r = valid.clone();
                r["notice_to"] = json!([]);
                r
            }),
            ("unknown review outcome", {
                let mut r = sample_review.clone();
                r["outcome"] = json!("restored");
                r
            }),
        ];
        for (label, record) in invalid_cases {
            let mut bad = record;
            bad["id"] = json!(format!("submission:bad-{label}"));
            assert_eq!(
                problem_code(post(&base, "/collaborate", DECIDER, &bad)),
                (422, "invalid_record".to_owned()),
                "{label}"
            );
        }
        assert_eq!(events(&base, DECIDER), before);
    })
    .await
    .unwrap();
    drop(host);
}

#[test]
fn emergency_review_state_never_clears_on_self_review() {
    assert_eq!(
        crate::store::emergency_review_state(false, true, None),
        "not_applicable"
    );
    assert_eq!(
        crate::store::emergency_review_state(false, false, None),
        "not_applicable"
    );
    assert_eq!(
        crate::store::emergency_review_state(true, true, None),
        "pending"
    );
    assert_eq!(
        crate::store::emergency_review_state(true, false, None),
        "pending"
    );
    assert_eq!(
        crate::store::emergency_review_state(true, false, Some(true)),
        "uncleared_self_review"
    );
    assert_eq!(
        crate::store::emergency_review_state(true, false, Some(false)),
        "uncleared_self_review"
    );
    assert_eq!(
        crate::store::emergency_review_state(true, true, Some(true)),
        "confirmed"
    );
    assert_eq!(
        crate::store::emergency_review_state(true, true, Some(false)),
        "not_supported"
    );
}

#[test]
fn sender_only_routing_names_only_grant_event_parties() {
    let event_json = json!({
        "type": "grant_event",
        "to": ["agent:grantee", "agent:peer"]
    })
    .to_string();
    assert!(crate::store::grant_event_party(
        "agent:grantee",
        &event_json
    ));
    assert!(crate::store::grant_event_party("agent:peer", &event_json));
    assert!(!crate::store::grant_event_party("agent:other", &event_json));

    let review_json = json!({
        "type": "grant_review",
        "to": ["agent:abc123", "agent:grantee"]
    })
    .to_string();
    assert!(crate::store::grant_event_party(
        "agent:abc123",
        &review_json
    ));
    assert!(!crate::store::grant_event_party(
        "agent:other",
        &review_json
    ));

    let message_json = json!({
        "type": "message",
        "to": ["agent:peer"]
    })
    .to_string();
    assert!(!crate::store::grant_event_party(
        "agent:peer",
        &message_json
    ));
}
