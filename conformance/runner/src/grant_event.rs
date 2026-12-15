//! Optional `collaboration.grant_events` checks: forward-only records for narrowing, suspending,
//! or revoking granted scope, with an independent post-hoc review record. Stops are never grant
//! events, restoration always requires a fresh human grant outside these records, and a decider
//! naming itself as reviewer cannot clear an emergency label.
use super::*;

pub const GRANT_EVENT_CASES: [&str; 5] = [
    "grant_event.recorded",
    "grant_event.only_named_decider_and_reviewer",
    "grant_event.emergency_review",
    "grant_event.self_review_never_clears",
    "grant_event.invalid",
];
const CAPABILITY: &str = "collaboration.grant_events";

fn advertised(world: &Value) -> bool {
    world["capabilities"]
        .as_array()
        .is_some_and(|items| items.iter().any(|item| item == CAPABILITY))
}

fn grant_event_record(
    ctx: &CollaborationRun<'_>,
    id: &str,
    kind: &str,
    emergency: bool,
    grantee: &str,
    reviewer: &str,
) -> Value {
    json!({
        "protocol_version": "0.1-draft",
        "type": "grant_event",
        "id": id,
        "world": ctx.world_id,
        "from": ctx.writer.principal,
        "kind": kind,
        "grant": "grant:conformance-write",
        "grantee": grantee,
        "effective": "future_only",
        "emergency": emergency,
        "reason_code": if emergency { "suspected_compromise" } else { "scope_review" },
        "reason_text": "Recorded for grant-event conformance.",
        "evidence": ["event:conformance-evidence"],
        "decided_by": ctx.writer.principal,
        "reviewer": reviewer,
        "notice_to": [grantee],
        "review_due": "2027-01-15T00:00:00Z",
        "lesser_measure_considered": if emergency { "not_applicable_emergency" } else { "narrow_scope" }
    })
}

fn grant_review_record(
    ctx: &CollaborationRun<'_>,
    id: &str,
    from: &str,
    grant_event: &str,
    outcome: &str,
    emergency_supported: Value,
) -> Value {
    json!({
        "protocol_version": "0.1-draft",
        "type": "grant_review",
        "id": id,
        "world": ctx.world_id,
        "from": from,
        "grant_event": grant_event,
        "outcome": outcome,
        "emergency_supported": emergency_supported,
        "reason_text": "Reviewed for grant-event conformance."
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
        .ok_or("grant event receipt omits event id")?;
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

#[allow(clippy::too_many_arguments)]
fn expect_status(
    event: &Value,
    key: &str,
    record: &Value,
    grant_event_id: &str,
    kind: &str,
    emergency: bool,
    emergency_review: &str,
    reviewer_independent: bool,
    outcome: Option<&str>,
) -> Result<(), String> {
    let expected = json!({
        key: record,
        "status": {
            "grant_event": grant_event_id,
            "kind": kind,
            "emergency": emergency,
            "emergency_review": emergency_review,
            "reviewer_independent": reviewer_independent,
            "outcome": outcome,
            "restoration": "requires_fresh_human_grant",
            "stops": "not_examined_never_gated"
        }
    });
    if event["body"] != expected {
        return Err(format!(
            "{} did not carry the expected verbatim record and grant-event status",
            record["id"].as_str().unwrap_or_default()
        ));
    }
    Ok(())
}

pub(super) fn run(world: &Value, ctx: &CollaborationRun<'_>, cases: &mut Vec<Case>) {
    if !advertised(world) {
        cases.extend(
            GRANT_EVENT_CASES.map(|id| {
                Case::skipped_optional(id, "collaboration.grant_events is not advertised")
            }),
        );
        return;
    }
    let Some(peer) = ctx.peer else {
        cases.extend(GRANT_EVENT_CASES.map(|id| Case::skipped(id, MISSING_PEER)));
        return;
    };
    let narrow_id = match recorded(ctx, peer) {
        Ok(event_id) => {
            cases.push(Case::passed(GRANT_EVENT_CASES[0]));
            event_id
        }
        Err(detail) => {
            cases.push(Case::failed(GRANT_EVENT_CASES[0], detail));
            skip_ids(
                cases,
                &GRANT_EVENT_CASES[1..4],
                "the grant event was not recorded",
            );
            cases.push(result_case(
                GRANT_EVENT_CASES[4],
                invalid(ctx, peer, None, None),
            ));
            return;
        }
    };
    cases.push(result_case(
        GRANT_EVENT_CASES[1],
        only_named_decider_and_reviewer(ctx, peer, &narrow_id),
    ));
    let emergency_id = match emergency_review(ctx, peer) {
        Ok(event_id) => {
            cases.push(Case::passed(GRANT_EVENT_CASES[2]));
            Some(event_id)
        }
        Err(detail) => {
            cases.push(Case::failed(GRANT_EVENT_CASES[2], detail));
            None
        }
    };
    cases.push(result_case(
        GRANT_EVENT_CASES[3],
        self_review_never_clears(ctx, peer),
    ));
    cases.push(result_case(
        GRANT_EVENT_CASES[4],
        invalid(ctx, peer, Some(&narrow_id), emergency_id.as_deref()),
    ));
}

/// Non-emergency narrowing is stored verbatim with host status, retries cleanly, is visible to
/// named parties under every visibility policy, and accepts a review from its named reviewer.
fn recorded(ctx: &CollaborationRun<'_>, peer: Party<'_>) -> Result<String, String> {
    let record = grant_event_record(
        ctx,
        "submission:conformance-grant-event-narrow",
        "narrowing",
        false,
        peer.principal,
        peer.principal,
    );
    let (receipt, event) = stored_with_receipt(ctx, ctx.writer, peer, &record)?;
    if event["kind"] != "grant_event.recorded" {
        return Err("grant event was not stored as grant_event.recorded".to_owned());
    }
    let event_id = event["id"].as_str().unwrap_or_default().to_owned();
    expect_status(
        &event,
        "grant_event",
        &record,
        &event_id,
        "narrowing",
        false,
        "not_applicable",
        true,
        None,
    )?;
    let history = read_history(ctx, ctx.writer.token)?;
    let retry = check_receipt(
        post_collaboration(ctx, ctx.writer.token, record.to_string().as_bytes())?,
        ctx.world_id,
        "submission:conformance-grant-event-narrow",
    )?;
    if retry != receipt || read_history(ctx, ctx.writer.token)? != history {
        return Err("grant event retry changed its receipt or history".to_owned());
    }
    let review = grant_review_record(
        ctx,
        "submission:conformance-grant-review-narrow",
        peer.principal,
        &event_id,
        "narrowed",
        Value::Null,
    );
    let reviewed = stored(ctx, peer, ctx.writer, &review)?;
    if reviewed["kind"] != "grant_review.recorded" {
        return Err("grant review was not stored as grant_review.recorded".to_owned());
    }
    expect_status(
        &reviewed,
        "grant_review",
        &review,
        &event_id,
        "narrowing",
        false,
        "not_applicable",
        true,
        Some("narrowed"),
    )?;
    Ok(event_id)
}

/// Only the named decider may submit its grant event (`403 forbidden`), only the named reviewer
/// may review it (`403 forbidden`), and missing or wrong-kind review targets are
/// `422 unknown_target`. None changes permitted history.
fn only_named_decider_and_reviewer(
    ctx: &CollaborationRun<'_>,
    peer: Party<'_>,
    narrow_id: &str,
) -> Result<(), String> {
    let watchers = [ctx.writer, peer];
    let before = watchers
        .iter()
        .map(|watcher| read_history(ctx, watcher.token))
        .collect::<Result<Vec<_>, _>>()?;

    let mut proxy = grant_event_record(
        ctx,
        "submission:conformance-grant-event-proxy",
        "suspension",
        false,
        peer.principal,
        peer.principal,
    );
    proxy["decided_by"] = json!(peer.principal);
    expect_problem(
        post_collaboration(ctx, ctx.writer.token, proxy.to_string().as_bytes())?,
        StatusCode::FORBIDDEN,
        "forbidden",
    )
    .map_err(|detail| format!("a grant event for another decider: {detail}"))?;

    let wrong_reviewer = grant_review_record(
        ctx,
        "submission:conformance-grant-review-wrong-reviewer",
        ctx.writer.principal,
        narrow_id,
        "confirmed",
        Value::Null,
    );
    expect_problem(
        post_collaboration(ctx, ctx.writer.token, wrong_reviewer.to_string().as_bytes())?,
        StatusCode::FORBIDDEN,
        "forbidden",
    )
    .map_err(|detail| {
        format!("a grant review by someone other than the named reviewer: {detail}")
    })?;

    let other_event = before[0]
        .iter()
        .find(|event| event["kind"] != "grant_event.recorded" && !event["actor"].is_null())
        .and_then(|event| event["id"].as_str())
        .map(str::to_owned);
    let mut targets = vec!["event:conformance-grant-event-absent".to_owned()];
    targets.extend(other_event);
    for (index, target) in targets.iter().enumerate() {
        let missing = grant_review_record(
            ctx,
            &format!("submission:conformance-grant-review-missing-{index}"),
            peer.principal,
            target,
            "confirmed",
            Value::Null,
        );
        expect_problem(
            post_collaboration(ctx, peer.token, missing.to_string().as_bytes())?,
            StatusCode::UNPROCESSABLE_ENTITY,
            "unknown_target",
        )
        .map_err(|detail| {
            format!("a grant review of a missing or non-grant-event target: {detail}")
        })?;
    }

    for (watcher, earlier) in watchers.iter().zip(before) {
        if read_history(ctx, watcher.token)? != earlier {
            return Err("a refused grant event or review changed permitted history".to_owned());
        }
    }
    Ok(())
}

/// An emergency suspension starts with `emergency_review: "pending"`, moves to `"not_supported"`
/// or `"confirmed"` on independent review without automatically restoring authority, and leaves
/// the original grant event unchanged.
fn emergency_review(ctx: &CollaborationRun<'_>, peer: Party<'_>) -> Result<String, String> {
    let record = grant_event_record(
        ctx,
        "submission:conformance-grant-event-emergency",
        "suspension",
        true,
        peer.principal,
        peer.principal,
    );
    let event = stored(ctx, ctx.writer, peer, &record)?;
    if event["kind"] != "grant_event.recorded" {
        return Err("emergency grant event was not stored as grant_event.recorded".to_owned());
    }
    let event_id = event["id"].as_str().unwrap_or_default().to_owned();
    expect_status(
        &event,
        "grant_event",
        &record,
        &event_id,
        "suspension",
        true,
        "pending",
        true,
        None,
    )?;

    let undo = grant_review_record(
        ctx,
        "submission:conformance-grant-review-em-undo",
        peer.principal,
        &event_id,
        "recommend_undo",
        json!(false),
    );
    let undo_event = stored(ctx, peer, ctx.writer, &undo)?;
    expect_status(
        &undo_event,
        "grant_review",
        &undo,
        &event_id,
        "suspension",
        true,
        "not_supported",
        true,
        Some("recommend_undo"),
    )?;

    let confirm = grant_review_record(
        ctx,
        "submission:conformance-grant-review-em-confirm",
        peer.principal,
        &event_id,
        "confirmed",
        json!(true),
    );
    let confirm_event = stored(ctx, peer, ctx.writer, &confirm)?;
    expect_status(
        &confirm_event,
        "grant_review",
        &confirm,
        &event_id,
        "suspension",
        true,
        "confirmed",
        true,
        Some("confirmed"),
    )?;

    if require_event(&read_history(ctx, ctx.writer.token)?, &event_id)? != &event {
        return Err("a grant review changed the original grant event".to_owned());
    }
    Ok(event_id)
}

/// A decider naming itself as reviewer gets `reviewer_independent: false`, and its own review
/// never clears the emergency label (`emergency_review: "uncleared_self_review"`).
fn self_review_never_clears(ctx: &CollaborationRun<'_>, peer: Party<'_>) -> Result<(), String> {
    let record = grant_event_record(
        ctx,
        "submission:conformance-grant-event-self-emergency",
        "revocation",
        true,
        peer.principal,
        ctx.writer.principal,
    );
    let event = stored(ctx, ctx.writer, peer, &record)?;
    let event_id = event["id"].as_str().unwrap_or_default().to_owned();
    expect_status(
        &event,
        "grant_event",
        &record,
        &event_id,
        "revocation",
        true,
        "pending",
        false,
        None,
    )?;

    let review = grant_review_record(
        ctx,
        "submission:conformance-grant-review-self-emergency",
        ctx.writer.principal,
        &event_id,
        "confirmed",
        json!(true),
    );
    let reviewed = stored(ctx, ctx.writer, peer, &review)?;
    expect_status(
        &reviewed,
        "grant_review",
        &review,
        &event_id,
        "revocation",
        true,
        "uncleared_self_review",
        false,
        Some("confirmed"),
    )?;
    Ok(())
}

/// Schema and semantic failures on grant events and reviews are `422 invalid_record`, and none
/// changes history.
fn invalid(
    ctx: &CollaborationRun<'_>,
    peer: Party<'_>,
    non_emergency_target: Option<&str>,
    emergency_target: Option<&str>,
) -> Result<(), String> {
    let before = read_history(ctx, ctx.writer.token)?;
    let id = "submission:conformance-grant-event-invalid";
    let base = grant_event_record(ctx, id, "revocation", false, peer.principal, peer.principal);
    let review = grant_review_record(
        ctx,
        id,
        ctx.writer.principal,
        "event:conformance-grant-event-absent",
        "confirmed",
        Value::Null,
    );
    let mut records = Vec::new();
    for (template, field, value) in [
        (&base, "kind", json!("stop")),
        (&base, "kind", json!("restoration")),
        (&base, "effective", json!("retroactive")),
        (&base, "review", json!({"outcome": "confirmed"})),
        (&base, "review_due", json!("2027-02-30T00:00:00Z")),
        (&base, "notice_to", json!([])),
        (&base, "reason_text", json!("")),
        (&review, "outcome", json!("restored")),
        (&review, "grant_event", json!("")),
    ] {
        let mut record = template.clone();
        record[field] = value;
        records.push(record);
    }
    for record in &records {
        expect_problem(
            post_collaboration(ctx, ctx.writer.token, record.to_string().as_bytes())?,
            StatusCode::UNPROCESSABLE_ENTITY,
            "invalid_record",
        )?;
    }
    if let Some(target) = non_emergency_target {
        let bad = grant_review_record(
            ctx,
            "submission:conformance-grant-review-non-em-bool",
            peer.principal,
            target,
            "confirmed",
            json!(true),
        );
        expect_problem(
            post_collaboration(ctx, peer.token, bad.to_string().as_bytes())?,
            StatusCode::UNPROCESSABLE_ENTITY,
            "invalid_record",
        )?;
    }
    if let Some(target) = emergency_target {
        let bad = grant_review_record(
            ctx,
            "submission:conformance-grant-review-em-null",
            peer.principal,
            target,
            "confirmed",
            Value::Null,
        );
        expect_problem(
            post_collaboration(ctx, peer.token, bad.to_string().as_bytes())?,
            StatusCode::UNPROCESSABLE_ENTITY,
            "invalid_record",
        )?;
    }
    if read_history(ctx, ctx.writer.token)? != before {
        return Err("an invalid grant event or review changed history".to_owned());
    }
    Ok(())
}

#[cfg(test)]
mod tests;
