//! `collaboration.grant_paths`: per-activity grant paths fixed in advance in shared room history,
//! criteria-pinned reviews, and visible `review_not_held` records (docs/COLLABORATION_PROFILE.md,
//! Grant paths fixed in advance).

use crate::tests::{body_json, client, config};
use crate::{Credential, Visibility, start_test_host};
use reqwest::header::{AUTHORIZATION, CONTENT_TYPE};
use serde_json::{Value, json};
use tempfile::tempdir;

const GRANTOR: &str = "token-writer";
const SUBJECT: &str = "token-subject";
const OBSERVER: &str = "token-observer";
const OUTSIDER: &str = "token-outsider";
const MUTE: &str = "token-mute";

fn settings(dir: &std::path::Path, visibility: Visibility) -> crate::HostConfig {
    let mut cfg = config(dir, visibility);
    cfg.world_id = "civ:grant-paths".to_owned();
    cfg.max_payload_bytes = 16_384;
    cfg.credentials[0].principal = "operator:alice".to_owned();
    for (principal, token, read) in [
        ("agent:subject", SUBJECT, true),
        ("operator:bob", OBSERVER, true),
        ("agent:outsider", OUTSIDER, true),
        ("operator:mute", MUTE, false),
    ] {
        cfg.credentials.push(Credential {
            principal: principal.to_owned(),
            token: Some(token.to_owned()),
            read,
            write: true,
        });
    }
    cfg
}

fn grant_path_record(id: &str, grantor: &str, notice_to: Vec<&str>) -> Value {
    json!({
        "protocol_version": "0.1-draft",
        "type": "grant_path",
        "id": id,
        "world": "civ:grant-paths",
        "from": grantor,
        "activity": "activity:merge-docs",
        "grantor": grantor,
        "criteria": [
            {"check": "verified_reversible_actions", "min": 20, "checker": "third_party"}
        ],
        "binds_successors": true,
        "review_due": "2027-03-01T00:00:00Z",
        "on_missed_review": "record_review_not_held",
        "never_auto_grant": true,
        "family_symmetric": true,
        "grants": "nothing",
        "notice_to": notice_to
    })
}

fn grant_path_review_record(
    id: &str,
    from: &str,
    target: &str,
    criteria_sha256: &str,
    subject: &str,
    outcome: &str,
) -> Value {
    json!({
        "protocol_version": "0.1-draft",
        "type": "grant_path_review",
        "id": id,
        "world": "civ:grant-paths",
        "from": from,
        "grant_path": target,
        "criteria_sha256": criteria_sha256,
        "subject": subject,
        "outcome": outcome,
        "reason_text": "Checked against the published criteria digest.",
        "evidence": ["sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"]
    })
}

fn post_to(base: &str, path: &str, token: &str, body: &Value) -> (u16, Value) {
    let response = client()
        .post(format!("{base}{path}"))
        .header(AUTHORIZATION, format!("Bearer {token}"))
        .header(CONTENT_TYPE, "application/json")
        .body(body.to_string())
        .send()
        .unwrap();
    let status = response.status().as_u16();
    let parsed = body_json(response);
    (status, parsed)
}

fn post(base: &str, token: &str, body: &Value) -> (u16, Value) {
    post_to(base, "/collaborate", token, body)
}

fn events(base: &str, token: &str) -> Vec<Value> {
    let response = client()
        .get(format!("{base}/events"))
        .header(AUTHORIZATION, format!("Bearer {token}"))
        .send()
        .unwrap();
    assert_eq!(response.status(), 200);
    let page = body_json(response);
    page["events"].as_array().cloned().unwrap()
}

fn find(list: &[Value], id: &str) -> Option<Value> {
    list.iter()
        .find(|event| event["id"].as_str() == Some(id))
        .cloned()
}

fn exercise_policy(base: &str, visibility: Visibility) {
    // 1. Grantor publishes a grant path fixed in advance; host computes canonical criteria_sha256.
    let path = grant_path_record(
        "submission:gp-1",
        "operator:alice",
        vec!["agent:subject", "operator:bob"],
    );
    let (status, receipt) = post(base, GRANTOR, &path);
    assert_eq!(status, 200, "unexpected path response: {receipt}");
    let path_id = receipt["event_id"].as_str().unwrap().to_owned();

    // Exact retry returns the same receipt; changed bytes collide.
    let (retry_status, retry_receipt) = post(base, GRANTOR, &path);
    assert_eq!(retry_status, 200);
    assert_eq!(retry_receipt, receipt);
    let mut changed = path.clone();
    changed["activity"] = json!("activity:other");
    let (conflict_status, conflict_body) = post(base, GRANTOR, &changed);
    assert_eq!(conflict_status, 409);
    assert_eq!(conflict_body["code"], "id_conflict");

    // Expected canonical criteria digest matches fixture digest.
    let expected_digest =
        crate::store::grant_path_criteria_sha256(&path["criteria"]).expect("canonical digest");
    assert_eq!(
        expected_digest,
        "1886e2cec851847653b2f6ede1f27ea9f8e3b05e5f962e4d6fa917f9d00b7a58"
    );

    let grantor_events = events(base, GRANTOR);
    let stored = find(&grantor_events, &path_id).expect("grantor sees path");
    assert_eq!(stored["kind"], "grant_path.recorded");
    assert_eq!(
        stored["body"],
        json!({
            "grant_path": path,
            "status": {
                "grant_path": path_id,
                "activity": "activity:merge-docs",
                "criteria_sha256": expected_digest,
                "binds_successors": true,
                "outcome": Value::Null,
                "authority": "none_created",
                "decision": "requires_fresh_human_act"
            }
        })
    );

    // Notified parties always see the grant path; outsiders see it only under `members`.
    assert!(find(&events(base, SUBJECT), &path_id).is_some());
    assert!(find(&events(base, OBSERVER), &path_id).is_some());
    assert_eq!(
        find(&events(base, OUTSIDER), &path_id).is_some(),
        visibility == Visibility::Members
    );

    // 2. Non-grantor cannot submit `eligible`, `not_yet`, or `declined`.
    for outcome in ["eligible", "not_yet", "declined"] {
        let bad_actor = grant_path_review_record(
            &format!("submission:gp-non-grantor-{outcome}"),
            "agent:subject",
            &path_id,
            &expected_digest,
            "agent:subject",
            outcome,
        );
        let (st, body) = post(base, SUBJECT, &bad_actor);
        assert_eq!(st, 403, "expected 403 for {outcome}: {body}");
        assert_eq!(body["code"], "forbidden");
    }

    // 3. Grantor cannot evaluate itself (`subject == grantor`) or alter `criteria_sha256`.
    let self_eval = grant_path_review_record(
        "submission:gp-self-eval",
        "operator:alice",
        &path_id,
        &expected_digest,
        "operator:alice",
        "eligible",
    );
    let (st, body) = post(base, GRANTOR, &self_eval);
    assert_eq!(st, 422);
    assert_eq!(body["code"], "invalid_record");

    let wrong_digest = grant_path_review_record(
        "submission:gp-wrong-digest",
        "operator:alice",
        &path_id,
        &"f".repeat(64),
        "agent:subject",
        "eligible",
    );
    let (st, body) = post(base, GRANTOR, &wrong_digest);
    assert_eq!(st, 422);
    assert_eq!(body["code"], "invalid_record");

    // 4. Grantor submits a valid `eligible` review; authority stays `none_created`.
    let eligible = grant_path_review_record(
        "submission:gp-eligible",
        "operator:alice",
        &path_id,
        &expected_digest,
        "agent:subject",
        "eligible",
    );
    let (st, elig_receipt) = post(base, GRANTOR, &eligible);
    assert_eq!(st, 200, "unexpected eligible response: {elig_receipt}");
    let elig_id = elig_receipt["event_id"].as_str().unwrap().to_owned();
    let elig_event = find(&events(base, SUBJECT), &elig_id).expect("subject sees review");
    assert_eq!(elig_event["kind"], "grant_path_review.recorded");
    assert_eq!(elig_event["body"]["status"]["outcome"], "eligible");
    assert_eq!(elig_event["body"]["status"]["authority"], "none_created");
    assert_eq!(
        elig_event["body"]["status"]["decision"],
        "requires_fresh_human_act"
    );

    // 5. Any permitted reader (including subject and observer) may record `review_not_held`,
    //    and it still never creates authority.
    let missed = grant_path_review_record(
        "submission:gp-missed",
        "agent:subject",
        &path_id,
        &expected_digest,
        "agent:subject",
        "review_not_held",
    );
    let (st, missed_receipt) = post(base, SUBJECT, &missed);
    assert_eq!(
        st, 200,
        "unexpected missed-review response: {missed_receipt}"
    );
    let missed_id = missed_receipt["event_id"].as_str().unwrap().to_owned();
    let missed_event =
        find(&events(base, GRANTOR), &missed_id).expect("grantor sees missed review");
    assert_eq!(missed_event["body"]["status"]["outcome"], "review_not_held");
    assert_eq!(missed_event["body"]["status"]["authority"], "none_created");
    assert_eq!(
        missed_event["body"]["status"]["decision"],
        "requires_fresh_human_act"
    );

    // 6. Hidden path for outsider under restricted policies returns `422 unknown_target`.
    let outsider_missed = grant_path_review_record(
        "submission:gp-outsider-missed",
        "agent:outsider",
        &path_id,
        &expected_digest,
        "agent:outsider",
        "review_not_held",
    );
    let (st, body) = post(base, OUTSIDER, &outsider_missed);
    if visibility == Visibility::Members {
        assert_eq!(st, 200);
    } else {
        assert_eq!(st, 422);
        assert_eq!(body["code"], "unknown_target");
    }

    // 7. Write-only principal can still publish its own path and review its own path,
    //    while another principal's path is `422 unknown_target`.
    let mute_other = grant_path_review_record(
        "submission:gp-mute-other",
        "operator:mute",
        &path_id,
        &expected_digest,
        "agent:subject",
        "review_not_held",
    );
    let (st, body) = post(base, MUTE, &mute_other);
    assert_eq!(st, 422);
    assert_eq!(body["code"], "unknown_target");

    let mute_path = grant_path_record("submission:gp-mute-own", "operator:mute", vec![]);
    let (st, mute_receipt) = post(base, MUTE, &mute_path);
    assert_eq!(st, 200);
    let mute_path_id = mute_receipt["event_id"].as_str().unwrap().to_owned();
    let mute_review = grant_path_review_record(
        "submission:gp-mute-own-review",
        "operator:mute",
        &mute_path_id,
        &expected_digest,
        "agent:subject",
        "not_yet",
    );
    let (st, _) = post(base, MUTE, &mute_review);
    assert_eq!(st, 200);

    // 8. Client-supplied `to` on `grant_path` is preserved verbatim and never widens visibility.
    let mut with_to = grant_path_record("submission:gp-with-to", "operator:alice", vec![]);
    with_to["to"] = json!(["agent:outsider"]);
    let (st, with_to_receipt) = post(base, GRANTOR, &with_to);
    assert_eq!(st, 200);
    let with_to_id = with_to_receipt["event_id"].as_str().unwrap().to_owned();
    assert_eq!(
        find(&events(base, GRANTOR), &with_to_id).unwrap()["body"]["grant_path"]["to"],
        json!(["agent:outsider"])
    );
    assert_eq!(
        find(&events(base, OUTSIDER), &with_to_id).is_some(),
        visibility == Visibility::Members
    );
}

#[tokio::test]
async fn grant_paths_and_reviews_pin_criteria_and_never_auto_grant_under_every_policy() {
    for visibility in [
        Visibility::Members,
        Visibility::Addressed,
        Visibility::SenderOnly,
    ] {
        let dir = tempdir().unwrap();
        let running = start_test_host(settings(dir.path(), visibility))
            .await
            .unwrap();
        let base = running
            .discovery
            .trim_end_matches("/.well-known/agentciv")
            .to_owned();
        tokio::task::spawn_blocking(move || exercise_policy(&base, visibility))
            .await
            .unwrap();
        drop(running);
    }
}

#[tokio::test]
async fn grant_path_records_are_validated_and_stay_off_the_message_endpoint() {
    let dir = tempdir().unwrap();
    let running = start_test_host(settings(dir.path(), Visibility::Members))
        .await
        .unwrap();
    let base = running
        .discovery
        .trim_end_matches("/.well-known/agentciv")
        .to_owned();
    tokio::task::spawn_blocking(move || {
        let world = body_json(
            client()
                .get(format!("{base}/.well-known/agentciv"))
                .send()
                .unwrap(),
        );
        assert!(
            world["capabilities"]
                .as_array()
                .unwrap()
                .contains(&json!("collaboration.grant_paths"))
        );

        let valid = grant_path_record("submission:gp-msg", "operator:alice", vec![]);
        let (st, body) = post_to(&base, "/submit", GRANTOR, &valid);
        assert_eq!(st, 422);
        assert_eq!(body["code"], "unsupported_record_type");

        // Impersonating another grantor is 403 forbidden.
        let mut wrong_grantor = grant_path_record("submission:gp-imp", "operator:alice", vec![]);
        wrong_grantor["grantor"] = json!("operator:bob");
        let (st, body) = post(&base, GRANTOR, &wrong_grantor);
        assert_eq!(st, 403);
        assert_eq!(body["code"], "forbidden");

        // Invalid calendar date on `review_due` is 422 invalid_record.
        let mut bad_date = grant_path_record("submission:gp-date", "operator:alice", vec![]);
        bad_date["review_due"] = json!("2027-02-30T00:00:00Z");
        let (st, body) = post(&base, GRANTOR, &bad_date);
        assert_eq!(st, 422);
        assert_eq!(body["code"], "invalid_record");

        // Volume criteria, self-checking, grantee/family exemptions, and auto-grant flags are refused.
        let mut volume = grant_path_record("submission:gp-vol", "operator:alice", vec![]);
        volume["criteria"] =
            json!([{"check": "output_volume", "min": 50, "checker": "third_party"}]);
        let (st, body) = post(&base, GRANTOR, &volume);
        assert_eq!(st, 422);
        assert_eq!(body["code"], "invalid_record");

        let mut with_grantee = grant_path_record("submission:gp-grantee", "operator:alice", vec![]);
        with_grantee["grantee"] = json!("agent:subject");
        let (st, body) = post(&base, GRANTOR, &with_grantee);
        assert_eq!(st, 422);
        assert_eq!(body["code"], "invalid_record");

        // Duplicate criterion check names (e.g. conflicting minimums for the same check) are refused.
        let mut dup_check = grant_path_record("submission:gp-dup-check", "operator:alice", vec![]);
        dup_check["criteria"] = json!([
            {"check": "verified_reversible_actions", "min": 1, "checker": "third_party"},
            {"check": "verified_reversible_actions", "min": 20, "checker": "third_party"}
        ]);
        let (st, body) = post(&base, GRANTOR, &dup_check);
        assert_eq!(st, 422);
        assert_eq!(body["code"], "invalid_record");

        // Missing or wrong-kind target on grant_path_review is 422 unknown_target.
        let missing = grant_path_review_record(
            "submission:gp-missing",
            "operator:alice",
            "event:does-not-exist",
            &"a".repeat(64),
            "agent:subject",
            "eligible",
        );
        let (st, body) = post(&base, GRANTOR, &missing);
        assert_eq!(st, 422);
        assert_eq!(body["code"], "unknown_target");

        // Reviewing a message event returns 422 unknown_target.
        let msg = json!({
            "protocol_version": "0.1-draft",
            "type": "message",
            "id": "submission:msg-for-wrong-kind",
            "world": "civ:grant-paths",
            "from": "operator:alice",
            "to": ["agent:subject"],
            "body": {"text": "hello"}
        });
        let (st, msg_rcpt) = post_to(&base, "/submit", GRANTOR, &msg);
        assert_eq!(st, 200);
        let wrong_kind = grant_path_review_record(
            "submission:gp-wrong-kind",
            "operator:alice",
            msg_rcpt["event_id"].as_str().unwrap(),
            &"a".repeat(64),
            "agent:subject",
            "review_not_held",
        );
        let (st, body) = post(&base, GRANTOR, &wrong_kind);
        assert_eq!(st, 422);
        assert_eq!(body["code"], "unknown_target");
    })
    .await
    .unwrap();
    drop(running);
}

#[test]
fn sender_only_routing_names_only_grant_path_parties() {
    let path_json = json!({
        "type": "grant_path",
        "to": ["operator:alice", "agent:subject"]
    })
    .to_string();
    assert!(crate::store::grant_path_party("agent:subject", &path_json));
    assert!(!crate::store::grant_path_party(
        "agent:outsider",
        &path_json
    ));

    let review_json = json!({
        "type": "grant_path_review",
        "to": ["operator:alice", "agent:subject"]
    })
    .to_string();
    assert!(crate::store::grant_path_party(
        "operator:alice",
        &review_json
    ));
    assert!(!crate::store::grant_path_party(
        "agent:outsider",
        &review_json
    ));

    let msg_json = json!({
        "type": "message",
        "to": ["agent:subject"]
    })
    .to_string();
    assert!(!crate::store::grant_path_party("agent:subject", &msg_json));
}
