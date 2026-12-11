//! Optional `collaboration.grievances` checks: a grievance addressed to one principal is stored
//! verbatim, both parties can read it under every visibility policy, only its addressee can
//! answer it, and every reply outcome is recorded without changing the grievance. The runner
//! does not judge whether a reason is adequate; neither does the host.
use super::*;

pub const GRIEVANCE_CASES: [&str; 5] = [
    "grievance.recorded",
    "grievance.visible_to_both",
    "grievance.answer_only_by_addressee",
    "grievance.reply_outcomes",
    "grievance.invalid",
];
const CAPABILITY: &str = "collaboration.grievances";

fn advertised(world: &Value) -> bool {
    world["capabilities"]
        .as_array()
        .is_some_and(|items| items.iter().any(|item| item == CAPABILITY))
}

fn grievance_record(ctx: &CollaborationRun<'_>, id: &str, from: &str, to: &str) -> Value {
    json!({
        "protocol_version": "0.1-draft",
        "type": "grievance",
        "id": id,
        "world": ctx.world_id,
        "from": from,
        "to": [to],
        "about": "condition",
        "text": "A grievance recorded for conformance.",
        "reply_within_days": 7
    })
}

fn reply_record(
    ctx: &CollaborationRun<'_>,
    id: &str,
    from: &str,
    grievance: &str,
    outcome: &str,
) -> Value {
    json!({
        "protocol_version": "0.1-draft",
        "type": "grievance_reply",
        "id": id,
        "world": ctx.world_id,
        "from": from,
        "grievance": grievance,
        "outcome": outcome,
        "reason": "A reason recorded for conformance.",
        "reason_kind": "general"
    })
}

/// Whether a principal who is neither party can read a grievance or its replies.
fn bystander_can_see(visibility: &str) -> Result<bool, String> {
    match visibility {
        "members" => Ok(true),
        "addressed" | "sender_only" => Ok(false),
        _ => Err("world advertises an unknown history visibility".to_owned()),
    }
}

/// The grievance the writer files against the peer, with its receipt and stored event.
struct Filed {
    record: Value,
    event_id: String,
    event: Value,
}

pub(super) fn run(world: &Value, ctx: &CollaborationRun<'_>, cases: &mut Vec<Case>) {
    if !advertised(world) {
        cases
            .extend(GRIEVANCE_CASES.map(|id| {
                Case::skipped_optional(id, "collaboration.grievances is not advertised")
            }));
        return;
    }
    let Some(peer) = ctx.peer else {
        cases.extend(GRIEVANCE_CASES.map(|id| Case::skipped(id, MISSING_PEER)));
        return;
    };
    let filed = match recorded(ctx, peer) {
        Ok(filed) => {
            cases.push(Case::passed(GRIEVANCE_CASES[0]));
            filed
        }
        Err(detail) => {
            cases.push(Case::failed(GRIEVANCE_CASES[0], detail));
            skip_ids(
                cases,
                &GRIEVANCE_CASES[1..4],
                "the grievance was not recorded",
            );
            cases.push(result_case(GRIEVANCE_CASES[4], invalid(ctx, peer)));
            return;
        }
    };
    cases.push(result_case(
        GRIEVANCE_CASES[1],
        visible_to_both(ctx, peer, &filed),
    ));
    cases.push(result_case(
        GRIEVANCE_CASES[2],
        answer_only_by_addressee(ctx, peer, &filed),
    ));
    cases.push(result_case(
        GRIEVANCE_CASES[3],
        reply_outcomes(ctx, peer, &filed),
    ));
    cases.push(result_case(GRIEVANCE_CASES[4], invalid(ctx, peer)));
}

/// The writer files a grievance addressed to the peer. It is stored verbatim with the writer
/// as actor, and a byte-identical retry returns the same receipt without a second event.
fn recorded(ctx: &CollaborationRun<'_>, peer: Party<'_>) -> Result<Filed, String> {
    let id = "submission:conformance-grievance-1";
    let record = grievance_record(ctx, id, ctx.writer.principal, peer.principal);
    let bytes = record.to_string().into_bytes();
    let receipt = check_receipt(
        post_collaboration(ctx, ctx.writer.token, &bytes)?,
        ctx.world_id,
        id,
    )?;
    let event_id = receipt["event_id"]
        .as_str()
        .ok_or("grievance receipt omits event id")?
        .to_owned();
    let history = read_history(ctx, ctx.writer.token)?;
    let event = require_event(&history, &event_id)?.clone();
    if event["kind"] != "grievance.recorded"
        || event["actor"] != ctx.writer.principal
        || event["body"] != json!({"grievance": record})
    {
        return Err("grievance was not stored verbatim as grievance.recorded".to_owned());
    }
    let retry = check_receipt(
        post_collaboration(ctx, ctx.writer.token, &bytes)?,
        ctx.world_id,
        id,
    )?;
    if retry != receipt || read_history(ctx, ctx.writer.token)? != history {
        return Err("grievance retry changed its receipt or history".to_owned());
    }
    Ok(Filed {
        record,
        event_id,
        event,
    })
}

/// Both parties read the same event under every policy. The read-only reader, who is neither
/// party, reads it only under `members`.
fn visible_to_both(
    ctx: &CollaborationRun<'_>,
    peer: Party<'_>,
    filed: &Filed,
) -> Result<(), String> {
    let seen = read_history(ctx, peer.token)?;
    if require_event(&seen, &filed.event_id)? != &filed.event {
        return Err("the addressee reads a different grievance event".to_owned());
    }
    let bystander = read_history(ctx, ctx.reader.token)?
        .iter()
        .any(|event| event["id"] == filed.event_id.as_str());
    if bystander != bystander_can_see(ctx.visibility)? {
        return Err(format!(
            "a principal who is neither party {} the grievance under {}",
            if bystander { "reads" } else { "cannot read" },
            ctx.visibility
        ));
    }
    Ok(())
}

/// The author, who can see the grievance, is refused as `403 forbidden`; a missing target and
/// a target that is not a grievance are `422 unknown_target`. None of them is stored.
fn answer_only_by_addressee(
    ctx: &CollaborationRun<'_>,
    peer: Party<'_>,
    filed: &Filed,
) -> Result<(), String> {
    let watchers = [ctx.writer, peer];
    let before = watchers
        .iter()
        .map(|watcher| read_history(ctx, watcher.token))
        .collect::<Result<Vec<_>, _>>()?;
    let own = reply_record(
        ctx,
        "submission:conformance-grievance-own-reply",
        ctx.writer.principal,
        &filed.event_id,
        "changed",
    );
    expect_problem(
        post_collaboration(ctx, ctx.writer.token, own.to_string().as_bytes())?,
        StatusCode::FORBIDDEN,
        "forbidden",
    )
    .map_err(|detail| format!("a reply by the grievance's author: {detail}"))?;
    let other_event = before[0]
        .iter()
        .find(|event| event["kind"] != "grievance.recorded" && !event["actor"].is_null())
        .and_then(|event| event["id"].as_str())
        .map(str::to_owned);
    let mut targets = vec!["event:conformance-grievance-absent".to_owned()];
    targets.extend(other_event);
    for (index, target) in targets.iter().enumerate() {
        let missing = reply_record(
            ctx,
            &format!("submission:conformance-grievance-missing-{index}"),
            peer.principal,
            target,
            "declined",
        );
        expect_problem(
            post_collaboration(ctx, peer.token, missing.to_string().as_bytes())?,
            StatusCode::UNPROCESSABLE_ENTITY,
            "unknown_target",
        )
        .map_err(|detail| format!("a reply to a missing or non-grievance target: {detail}"))?;
    }
    for (watcher, earlier) in watchers.iter().zip(before) {
        if read_history(ctx, watcher.token)? != earlier {
            return Err("a refused reply changed permitted history".to_owned());
        }
    }
    Ok(())
}

/// The addressee answers three times, `deferred`, `declined`, then `changed`. Each reply is
/// stored verbatim as `grievance.answered`, both parties read it, the bystander reads it only
/// under `members`, and the grievance event is unchanged afterward.
fn reply_outcomes(
    ctx: &CollaborationRun<'_>,
    peer: Party<'_>,
    filed: &Filed,
) -> Result<(), String> {
    let mut answered = Vec::new();
    for outcome in ["deferred", "declined", "changed"] {
        let id = format!("submission:conformance-grievance-reply-{outcome}");
        let record = reply_record(ctx, &id, peer.principal, &filed.event_id, outcome);
        let receipt = check_receipt(
            post_collaboration(ctx, peer.token, record.to_string().as_bytes())?,
            ctx.world_id,
            &id,
        )?;
        let event_id = receipt["event_id"]
            .as_str()
            .ok_or("reply receipt omits event id")?
            .to_owned();
        answered.push((event_id, record));
    }
    let writer = read_history(ctx, ctx.writer.token)?;
    let addressee = read_history(ctx, peer.token)?;
    let bystander = read_history(ctx, ctx.reader.token)?;
    let expected = bystander_can_see(ctx.visibility)?;
    for (event_id, record) in &answered {
        let event = require_event(&writer, event_id)
            .map_err(|detail| format!("the grievance's author cannot read a reply: {detail}"))?;
        if event["kind"] != "grievance.answered"
            || event["actor"] != peer.principal
            || event["body"] != json!({"grievance_reply": record})
        {
            return Err("a reply was not stored verbatim as grievance.answered".to_owned());
        }
        if require_event(&addressee, event_id)? != event {
            return Err("the addressee reads a different reply event".to_owned());
        }
        if bystander.iter().any(|item| item["id"] == event_id.as_str()) != expected {
            return Err(format!(
                "a reply's visibility to a principal who is neither party is wrong under {}",
                ctx.visibility
            ));
        }
    }
    if require_event(&writer, &filed.event_id)? != &filed.event {
        return Err("answering changed or marked the grievance".to_owned());
    }
    if filed.event["body"]["grievance"] != filed.record {
        return Err("the grievance body changed".to_owned());
    }
    Ok(())
}

/// Schema failures of a grievance or a reply are `422 invalid_record` and none is stored.
fn invalid(ctx: &CollaborationRun<'_>, peer: Party<'_>) -> Result<(), String> {
    let before = read_history(ctx, ctx.writer.token)?;
    let base = grievance_record(
        ctx,
        "submission:conformance-grievance-invalid",
        ctx.writer.principal,
        peer.principal,
    );
    let mut records = Vec::new();
    for (field, value) in [
        ("to", json!([peer.principal, ctx.reader.principal])),
        ("about", json!("pay")),
        ("text", json!("")),
        ("reply_within_days", json!(0)),
        ("reply_within_days", json!(91)),
    ] {
        let mut record = base.clone();
        record[field] = value;
        records.push(record);
    }
    let mut reply = reply_record(
        ctx,
        "submission:conformance-grievance-invalid",
        ctx.writer.principal,
        "event:conformance-grievance-absent",
        "accepted",
    );
    records.push(reply.clone());
    reply["outcome"] = json!("deferred");
    reply["reason_kind"] = json!("boilerplate");
    records.push(reply);
    for record in &records {
        expect_problem(
            post_collaboration(ctx, ctx.writer.token, record.to_string().as_bytes())?,
            StatusCode::UNPROCESSABLE_ENTITY,
            "invalid_record",
        )?;
    }
    if read_history(ctx, ctx.writer.token)? != before {
        return Err("an invalid grievance or reply changed history".to_owned());
    }
    Ok(())
}

#[cfg(test)]
mod tests;
