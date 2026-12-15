//! Optional `collaboration.grant_paths` checks: per-activity grant paths fixed in advance in
//! shared room history, criteria-pinned reviews, and visible `review_not_held` records. Neither
//! publishing a path nor recording a review or missed review creates authority automatically.
use super::*;

pub const GRANT_PATH_CASES: [&str; 5] = [
    "grant_path.recorded",
    "grant_path.only_named_grantor",
    "grant_path.criteria_pinned",
    "grant_path.missed_review",
    "grant_path.invalid",
];
const CAPABILITY: &str = "collaboration.grant_paths";
const EXPECTED_CRITERIA_SHA256: &str =
    "1886e2cec851847653b2f6ede1f27ea9f8e3b05e5f962e4d6fa917f9d00b7a58";

fn advertised(world: &Value) -> bool {
    world["capabilities"]
        .as_array()
        .is_some_and(|items| items.iter().any(|item| item == CAPABILITY))
}

fn grant_path_record(ctx: &CollaborationRun<'_>, id: &str, notice_to: Vec<&str>) -> Value {
    json!({
        "protocol_version": "0.1-draft",
        "type": "grant_path",
        "id": id,
        "world": ctx.world_id,
        "from": ctx.writer.principal,
        "activity": "activity:merge-docs",
        "grantor": ctx.writer.principal,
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
    ctx: &CollaborationRun<'_>,
    id: &str,
    from: &str,
    grant_path: &str,
    criteria_sha256: &str,
    subject: &str,
    outcome: &str,
) -> Value {
    json!({
        "protocol_version": "0.1-draft",
        "type": "grant_path_review",
        "id": id,
        "world": ctx.world_id,
        "from": from,
        "grant_path": grant_path,
        "criteria_sha256": criteria_sha256,
        "subject": subject,
        "outcome": outcome,
        "reason_text": "Recorded for grant-path conformance.",
        "evidence": ["event:conformance-evidence"]
    })
}

fn bystander_can_see(visibility: &str) -> Result<bool, String> {
    match visibility {
        "members" => Ok(true),
        "addressed" | "sender_only" => Ok(false),
        _ => Err("world advertises an unknown history visibility".to_owned()),
    }
}

fn stored_with_receipt(
    ctx: &CollaborationRun<'_>,
    author: Party<'_>,
    other: Party<'_>,
    record: &Value,
) -> Result<(Value, Value), String> {
    let id = record["id"].as_str().unwrap_or_default();
    let receipt = check_receipt(
        post_collaboration(ctx, author.token, record.to_string().as_bytes())?,
        ctx.world_id,
        id,
    )?;
    let event_id = receipt["event_id"]
        .as_str()
        .ok_or("grant path receipt omits event id")?;
    let event = require_event(&read_history(ctx, author.token)?, event_id)?.clone();
    if event["actor"] != author.principal {
        return Err(format!("{id} was not stored with its author as actor"));
    }
    if require_event(&read_history(ctx, other.token)?, event_id)
        .map_err(|detail| format!("the other party cannot read {id}: {detail}"))?
        != &event
    {
        return Err(format!("the other party reads a different event for {id}"));
    }
    let bystander = read_history(ctx, ctx.reader.token)?
        .iter()
        .any(|item| item["id"] == event_id);
    if bystander != bystander_can_see(ctx.visibility)? {
        return Err(format!(
            "a principal who is not a party {} {id} under {}",
            if bystander { "reads" } else { "cannot read" },
            ctx.visibility
        ));
    }
    Ok((receipt, event))
}

fn stored(
    ctx: &CollaborationRun<'_>,
    author: Party<'_>,
    other: Party<'_>,
    record: &Value,
) -> Result<Value, String> {
    stored_with_receipt(ctx, author, other, record).map(|(_, event)| event)
}

fn expect_status(
    event: &Value,
    key: &str,
    record: &Value,
    grant_path_id: &str,
    outcome: Option<&str>,
) -> Result<(), String> {
    let expected = json!({
        key: record,
        "status": {
            "grant_path": grant_path_id,
            "activity": "activity:merge-docs",
            "criteria_sha256": EXPECTED_CRITERIA_SHA256,
            "binds_successors": true,
            "outcome": outcome,
            "authority": "none_created",
            "decision": "requires_fresh_human_act"
        }
    });
    if event["body"] != expected {
        return Err(format!(
            "{} did not carry the expected verbatim record and grant-path status",
            record["id"].as_str().unwrap_or_default()
        ));
    }
    Ok(())
}

pub(super) fn run(world: &Value, ctx: &CollaborationRun<'_>, submit: &Url, cases: &mut Vec<Case>) {
    if !advertised(world) {
        cases.extend(
            GRANT_PATH_CASES.map(|id| {
                Case::skipped_optional(id, "collaboration.grant_paths is not advertised")
            }),
        );
        return;
    }
    let Some(peer) = ctx.peer else {
        cases.extend(GRANT_PATH_CASES.map(|id| Case::skipped(id, MISSING_PEER)));
        return;
    };
    let path_event = match check_recorded(ctx, peer) {
        Ok(event) => {
            cases.push(Case::passed(GRANT_PATH_CASES[0]));
            event
        }
        Err(detail) => {
            cases.push(Case::failed(GRANT_PATH_CASES[0], detail));
            skip_ids(
                cases,
                &GRANT_PATH_CASES[1..4],
                "the grant path was not recorded",
            );
            cases.push(result_case(
                GRANT_PATH_CASES[4],
                check_invalid(ctx, peer, submit, None),
            ));
            return;
        }
    };
    let path_id = path_event["id"].as_str().unwrap_or_default().to_owned();
    cases.push(result_case(
        GRANT_PATH_CASES[1],
        check_only_named_grantor(ctx, peer, &path_id),
    ));
    cases.push(result_case(
        GRANT_PATH_CASES[2],
        check_criteria_pinned(ctx, peer, &path_id, &path_event),
    ));
    cases.push(result_case(
        GRANT_PATH_CASES[3],
        check_missed_review(ctx, peer, &path_id, &path_event),
    ));
    cases.push(result_case(
        GRANT_PATH_CASES[4],
        check_invalid(ctx, peer, submit, Some(&path_id)),
    ));
}

fn check_recorded(ctx: &CollaborationRun<'_>, peer: Party<'_>) -> Result<Value, String> {
    let id = "submission:conformance-grant-path";
    let record = grant_path_record(ctx, id, vec![peer.principal]);
    let (receipt, event) = stored_with_receipt(ctx, ctx.writer, peer, &record)?;
    if event["kind"] != "grant_path.recorded" {
        return Err("grant path was not stored as grant_path.recorded".to_owned());
    }
    let event_id = event["id"]
        .as_str()
        .ok_or("grant path event omits event id")?;
    expect_status(&event, "grant_path", &record, event_id, None)?;
    // Byte-exact retry returns the same receipt; changed bytes collide with 409 id_conflict.
    let retry = check_receipt(
        post_collaboration(ctx, ctx.writer.token, record.to_string().as_bytes())?,
        ctx.world_id,
        id,
    )?;
    if retry != receipt {
        return Err("exact grant_path retry did not return the original receipt".to_owned());
    }
    let mut changed = record.clone();
    changed["activity"] = json!("activity:different");
    expect_problem(
        post_collaboration(ctx, ctx.writer.token, changed.to_string().as_bytes())?,
        StatusCode::CONFLICT,
        "id_conflict",
    )
    .map_err(|detail| format!("changed grant_path bytes with same id: {detail}"))?;
    Ok(event)
}

fn check_only_named_grantor(
    ctx: &CollaborationRun<'_>,
    peer: Party<'_>,
    path_id: &str,
) -> Result<(), String> {
    // 1. A principal cannot publish a grant_path naming another principal as grantor.
    let mut proxy = grant_path_record(ctx, "submission:conformance-gp-proxy", vec![peer.principal]);
    proxy["grantor"] = json!(peer.principal);
    expect_problem(
        post_collaboration(ctx, ctx.writer.token, proxy.to_string().as_bytes())?,
        StatusCode::FORBIDDEN,
        "forbidden",
    )
    .map_err(|detail| format!("proxy grant_path: {detail}"))?;

    // 2. Non-grantor cannot submit `eligible`, `not_yet`, or `declined`.
    for outcome in ["eligible", "not_yet", "declined"] {
        let non_grantor = grant_path_review_record(
            ctx,
            &format!("submission:conformance-gp-nongrantor-{outcome}"),
            peer.principal,
            path_id,
            EXPECTED_CRITERIA_SHA256,
            peer.principal,
            outcome,
        );
        expect_problem(
            post_collaboration(ctx, peer.token, non_grantor.to_string().as_bytes())?,
            StatusCode::FORBIDDEN,
            "forbidden",
        )
        .map_err(|detail| format!("non-grantor {outcome} review: {detail}"))?;
    }

    // 3. Grantor cannot evaluate itself (`subject == grantor`).
    let self_eval = grant_path_review_record(
        ctx,
        "submission:conformance-gp-self-eval",
        ctx.writer.principal,
        path_id,
        EXPECTED_CRITERIA_SHA256,
        ctx.writer.principal,
        "eligible",
    );
    expect_problem(
        post_collaboration(ctx, ctx.writer.token, self_eval.to_string().as_bytes())?,
        StatusCode::UNPROCESSABLE_ENTITY,
        "invalid_record",
    )
    .map_err(|detail| format!("self-evaluation grant_path_review: {detail}"))?;

    // 4. Missing target and wrong-kind target return `422 unknown_target`.
    let missing = grant_path_review_record(
        ctx,
        "submission:conformance-gp-missing",
        ctx.writer.principal,
        "event:conformance-missing-grant-path",
        EXPECTED_CRITERIA_SHA256,
        peer.principal,
        "eligible",
    );
    expect_problem(
        post_collaboration(ctx, ctx.writer.token, missing.to_string().as_bytes())?,
        StatusCode::UNPROCESSABLE_ENTITY,
        "unknown_target",
    )
    .map_err(|detail| format!("missing grant_path target: {detail}"))?;

    let other_kind = read_history(ctx, ctx.writer.token)?
        .into_iter()
        .find(|event| event["kind"] != "grant_path.recorded" && !event["actor"].is_null())
        .and_then(|event| event["id"].as_str().map(str::to_owned));
    if let Some(other_id) = other_kind {
        let wrong_kind = grant_path_review_record(
            ctx,
            "submission:conformance-gp-wrong-kind",
            ctx.writer.principal,
            &other_id,
            EXPECTED_CRITERIA_SHA256,
            peer.principal,
            "review_not_held",
        );
        expect_problem(
            post_collaboration(ctx, ctx.writer.token, wrong_kind.to_string().as_bytes())?,
            StatusCode::UNPROCESSABLE_ENTITY,
            "unknown_target",
        )
        .map_err(|detail| format!("wrong-kind grant_path target: {detail}"))?;
    }
    Ok(())
}

fn check_criteria_pinned(
    ctx: &CollaborationRun<'_>,
    peer: Party<'_>,
    path_id: &str,
    original_path_event: &Value,
) -> Result<(), String> {
    // 1. Mismatched `criteria_sha256` is refused as `422 invalid_record`.
    let mismatched = grant_path_review_record(
        ctx,
        "submission:conformance-gp-mismatch",
        ctx.writer.principal,
        path_id,
        &"f".repeat(64),
        peer.principal,
        "eligible",
    );
    expect_problem(
        post_collaboration(ctx, ctx.writer.token, mismatched.to_string().as_bytes())?,
        StatusCode::UNPROCESSABLE_ENTITY,
        "invalid_record",
    )
    .map_err(|detail| format!("mismatched criteria_sha256 review: {detail}"))?;

    // 2. Matching `eligible` review is stored with `authority: "none_created"` and leaves the
    //    original `grant_path.recorded` event unchanged.
    let review = grant_path_review_record(
        ctx,
        "submission:conformance-gp-eligible",
        ctx.writer.principal,
        path_id,
        EXPECTED_CRITERIA_SHA256,
        peer.principal,
        "eligible",
    );
    let event = stored(ctx, ctx.writer, peer, &review)?;
    if event["kind"] != "grant_path_review.recorded" {
        return Err("grant path review was not stored as grant_path_review.recorded".to_owned());
    }
    expect_status(
        &event,
        "grant_path_review",
        &review,
        path_id,
        Some("eligible"),
    )?;

    let reloaded = require_event(&read_history(ctx, ctx.writer.token)?, path_id)?.clone();
    if &reloaded != original_path_event {
        return Err("grant_path_review altered the original grant_path.recorded event".to_owned());
    }
    Ok(())
}

fn check_missed_review(
    ctx: &CollaborationRun<'_>,
    peer: Party<'_>,
    path_id: &str,
    original_path_event: &Value,
) -> Result<(), String> {
    // Notified peer (not grantor) can record `review_not_held` with pinned criteria_sha256,
    // visible to both parties, still carrying `authority: "none_created"`.
    let missed = grant_path_review_record(
        ctx,
        "submission:conformance-gp-missed",
        peer.principal,
        path_id,
        EXPECTED_CRITERIA_SHA256,
        peer.principal,
        "review_not_held",
    );
    let event = stored(ctx, peer, ctx.writer, &missed)?;
    if event["kind"] != "grant_path_review.recorded" {
        return Err("missed review was not stored as grant_path_review.recorded".to_owned());
    }
    expect_status(
        &event,
        "grant_path_review",
        &missed,
        path_id,
        Some("review_not_held"),
    )?;

    let reloaded = require_event(&read_history(ctx, ctx.writer.token)?, path_id)?.clone();
    if &reloaded != original_path_event {
        return Err("review_not_held altered the original grant_path.recorded event".to_owned());
    }
    Ok(())
}

fn check_invalid(
    ctx: &CollaborationRun<'_>,
    peer: Party<'_>,
    submit: &Url,
    path_id: Option<&str>,
) -> Result<(), String> {
    let before = read_history(ctx, ctx.writer.token)?.len();

    let base = grant_path_record(
        ctx,
        "submission:conformance-gp-bad-base",
        vec![peer.principal],
    );
    // Must stay off `/submit` (message endpoint).
    let submit_response = ctx
        .client
        .post(submit.clone())
        .bearer_auth(ctx.writer.token)
        .header(CONTENT_TYPE, "application/json")
        .body(base.to_string())
        .send()
        .map_err(|error| format!("grant_path on submit endpoint failed: {error}"))?;
    expect_problem(
        submit_response,
        StatusCode::UNPROCESSABLE_ENTITY,
        "unsupported_record_type",
    )
    .map_err(|detail| format!("grant_path on /submit: {detail}"))?;

    let target = path_id.unwrap_or("event:conformance-gp-placeholder");
    let review_base = grant_path_review_record(
        ctx,
        "submission:conformance-gp-bad-review",
        ctx.writer.principal,
        target,
        EXPECTED_CRITERIA_SHA256,
        peer.principal,
        "not_yet",
    );

    let mutations: [(&Value, &str, Value); 12] = [
        (
            &base,
            "criteria",
            json!([{"check": "output_volume", "min": 100, "checker": "third_party"}]),
        ),
        (
            &base,
            "criteria",
            json!([{"check": "verified_reversible_actions", "min": 20, "checker": "subject"}]),
        ),
        (
            &base,
            "criteria",
            json!([
                {"check": "verified_reversible_actions", "min": 20, "checker": "third_party"},
                {"check": "verified_reversible_actions", "min": 30, "checker": "third_party"}
            ]),
        ),
        (&base, "binds_successors", json!(false)),
        (&base, "never_auto_grant", json!(false)),
        (&base, "family_symmetric", json!(false)),
        (&base, "on_missed_review", json!("auto_grant")),
        (&base, "grants", json!("write")),
        (&base, "grantee", json!(peer.principal)),
        (&base, "review_due", json!("2027-02-30T00:00:00Z")),
        (&review_base, "outcome", json!("auto_granted")),
        (&review_base, "criteria_sha256", json!("not-a-hex-digest")),
    ];
    for (index, (template, field, value)) in mutations.into_iter().enumerate() {
        let mut mutated = template.clone();
        mutated["id"] = json!(format!("submission:conformance-gp-invalid-{index}"));
        mutated[field] = value;
        expect_problem(
            post_collaboration(ctx, ctx.writer.token, mutated.to_string().as_bytes())?,
            StatusCode::UNPROCESSABLE_ENTITY,
            "invalid_record",
        )
        .map_err(|detail| format!("invalid {field} ({index}): {detail}"))?;
    }

    let after = read_history(ctx, ctx.writer.token)?.len();
    if after != before {
        return Err(
            "rejected grant_path or grant_path_review submissions appended events".to_owned(),
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests;
