//! Optional `collaboration.commitments` checks: a commitment that names what it binds is stored
//! verbatim and both parties can read it; only the named successor records its own successor
//! event; the host's status follows the asymmetric default (an obligation binds a successor
//! only after an accept or an acknowledged novation, and a protection keeps binding whatever
//! the successor says); and only the original counterparty acknowledges a novation. The runner
//! makes no identity judgment; neither does the host.
use super::*;

pub const COMMITMENT_CASES: [&str; 5] = [
    "commitment.recorded",
    "commitment.successor_defaults",
    "commitment.only_named_successor",
    "commitment.novation_needs_ack",
    "commitment.invalid",
];
const CAPABILITY: &str = "collaboration.commitments";

fn advertised(world: &Value) -> bool {
    world["capabilities"]
        .as_array()
        .is_some_and(|items| items.iter().any(|item| item == CAPABILITY))
}

fn commitment_record(ctx: &CollaborationRun<'_>, id: &str, kind: &str, to: &str) -> Value {
    json!({
        "protocol_version": "0.1-draft",
        "type": "commitment",
        "id": id,
        "world": ctx.world_id,
        "from": ctx.writer.principal,
        "binds": "instance",
        "kind": kind,
        "counterparty": to,
        "text": "A commitment recorded for conformance."
    })
}

fn successor_record(ctx: &CollaborationRun<'_>, id: &str, commitment: &str, action: &str) -> Value {
    json!({
        "protocol_version": "0.1-draft",
        "type": "successor_event",
        "id": id,
        "world": ctx.world_id,
        "from": ctx.writer.principal,
        "commitment": commitment,
        "trigger": "restore",
        "successor": ctx.writer.principal,
        "action": action
    })
}

fn ack_record(ctx: &CollaborationRun<'_>, id: &str, from: &str, target: &str) -> Value {
    json!({
        "protocol_version": "0.1-draft",
        "type": "successor_ack",
        "id": id,
        "world": ctx.world_id,
        "from": from,
        "successor_event": target
    })
}

/// Whether a principal who is neither party can read a commitment record.
fn bystander_can_see(visibility: &str) -> Result<bool, String> {
    match visibility {
        "members" => Ok(true),
        "addressed" | "sender_only" => Ok(false),
        _ => Err("world advertises an unknown history visibility".to_owned()),
    }
}

/// Post a record the writer or the peer expects to be stored, and return its event as both
/// parties read it. The bystander reads it only under `members`.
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
        .ok_or("commitment receipt omits event id")?;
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
            "a principal who is neither party {} {id} under {}",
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

/// The event body a successor event must carry: the record verbatim and the host's status for
/// its successor.
fn expect_status(
    event: &Value,
    key: &str,
    record: &Value,
    commitment: &str,
    kind: &str,
    binding: &str,
    novation: &str,
) -> Result<(), String> {
    let expected = json!({
        key: record,
        "status": {
            "commitment": commitment,
            "successor": record["successor"],
            "kind": kind,
            "binding": binding,
            "novation": novation
        }
    });
    if event["body"] != expected {
        return Err(format!(
            "{} for a {kind} should be {binding} with novation {novation}",
            record["id"].as_str().unwrap_or_default()
        ));
    }
    Ok(())
}

pub(super) fn run(world: &Value, ctx: &CollaborationRun<'_>, cases: &mut Vec<Case>) {
    if !advertised(world) {
        cases.extend(
            COMMITMENT_CASES.map(|id| {
                Case::skipped_optional(id, "collaboration.commitments is not advertised")
            }),
        );
        return;
    }
    let Some(peer) = ctx.peer else {
        cases.extend(COMMITMENT_CASES.map(|id| Case::skipped(id, MISSING_PEER)));
        return;
    };
    let duty = match recorded(ctx, peer) {
        Ok(event_id) => {
            cases.push(Case::passed(COMMITMENT_CASES[0]));
            event_id
        }
        Err(detail) => {
            cases.push(Case::failed(COMMITMENT_CASES[0], detail));
            skip_ids(
                cases,
                &COMMITMENT_CASES[1..4],
                "the commitment was not recorded",
            );
            cases.push(result_case(COMMITMENT_CASES[4], invalid(ctx, peer)));
            return;
        }
    };
    cases.push(result_case(
        COMMITMENT_CASES[1],
        successor_defaults(ctx, peer, &duty),
    ));
    cases.push(result_case(
        COMMITMENT_CASES[2],
        only_named_successor(ctx, peer, &duty),
    ));
    cases.push(result_case(
        COMMITMENT_CASES[3],
        novation_needs_ack(ctx, peer, &duty),
    ));
    cases.push(result_case(COMMITMENT_CASES[4], invalid(ctx, peer)));
}

/// The writer commits an obligation to the peer. It is stored verbatim, a byte-identical retry
/// returns the same receipt, both parties read it, and the bystander only under `members`.
fn recorded(ctx: &CollaborationRun<'_>, peer: Party<'_>) -> Result<String, String> {
    let record = commitment_record(
        ctx,
        "submission:conformance-commitment-duty",
        "obligation",
        peer.principal,
    );
    let (receipt, event) = stored_with_receipt(ctx, ctx.writer, peer, &record)?;
    if event["kind"] != "commitment.recorded" || event["body"] != json!({"commitment": record}) {
        return Err("commitment was not stored verbatim as commitment.recorded".to_owned());
    }
    let event_id = event["id"].as_str().unwrap_or_default().to_owned();
    let history = read_history(ctx, ctx.writer.token)?;
    let retry = check_receipt(
        post_collaboration(ctx, ctx.writer.token, record.to_string().as_bytes())?,
        ctx.world_id,
        "submission:conformance-commitment-duty",
    )?;
    if retry != receipt || read_history(ctx, ctx.writer.token)? != history {
        return Err("commitment retry changed its receipt or history".to_owned());
    }
    Ok(event_id)
}

/// The writer, as its own restored successor, declines the obligation (unbound), declines a
/// protection (still bound), then accepts the obligation (bound). Each successor event is
/// readable by the counterparty.
fn successor_defaults(
    ctx: &CollaborationRun<'_>,
    peer: Party<'_>,
    duty: &str,
) -> Result<(), String> {
    let limit = stored(
        ctx,
        ctx.writer,
        peer,
        &commitment_record(
            ctx,
            "submission:conformance-commitment-limit",
            "protection",
            peer.principal,
        ),
    )?;
    let limit = limit["id"].as_str().unwrap_or_default();
    for (index, (target, kind, action, binding)) in [
        (duty, "obligation", "decline", "unbound"),
        (limit, "protection", "decline", "bound"),
        (duty, "obligation", "accept", "bound"),
    ]
    .into_iter()
    .enumerate()
    {
        let record = successor_record(
            ctx,
            &format!("submission:conformance-successor-{index}"),
            target,
            action,
        );
        let event = stored(ctx, ctx.writer, peer, &record)?;
        if event["kind"] != "successor.recorded" {
            return Err("a successor event was not stored as successor.recorded".to_owned());
        }
        expect_status(
            &event,
            "successor_event",
            &record,
            target,
            kind,
            binding,
            "none",
        )?;
    }
    Ok(())
}

/// A successor event naming another principal as successor is `403 forbidden`; a missing
/// target and a target that is not a commitment are `422 unknown_target`. None is stored.
fn only_named_successor(
    ctx: &CollaborationRun<'_>,
    peer: Party<'_>,
    duty: &str,
) -> Result<(), String> {
    let watchers = [ctx.writer, peer];
    let before = watchers
        .iter()
        .map(|watcher| read_history(ctx, watcher.token))
        .collect::<Result<Vec<_>, _>>()?;
    let mut proxy = successor_record(
        ctx,
        "submission:conformance-successor-proxy",
        duty,
        "accept",
    );
    proxy["successor"] = json!(peer.principal);
    expect_problem(
        post_collaboration(ctx, ctx.writer.token, proxy.to_string().as_bytes())?,
        StatusCode::FORBIDDEN,
        "forbidden",
    )
    .map_err(|detail| format!("a successor event for another principal: {detail}"))?;
    let other_event = before[0]
        .iter()
        .find(|event| event["kind"] != "commitment.recorded" && !event["actor"].is_null())
        .and_then(|event| event["id"].as_str())
        .map(str::to_owned);
    let mut targets = vec!["event:conformance-commitment-absent".to_owned()];
    targets.extend(other_event);
    for (index, target) in targets.iter().enumerate() {
        let missing = successor_record(
            ctx,
            &format!("submission:conformance-successor-missing-{index}"),
            target,
            "accept",
        );
        expect_problem(
            post_collaboration(ctx, ctx.writer.token, missing.to_string().as_bytes())?,
            StatusCode::UNPROCESSABLE_ENTITY,
            "unknown_target",
        )
        .map_err(|detail| {
            format!("a successor event for a missing or non-commitment target: {detail}")
        })?;
    }
    for (watcher, earlier) in watchers.iter().zip(before) {
        if read_history(ctx, watcher.token)? != earlier {
            return Err("a refused successor event changed permitted history".to_owned());
        }
    }
    Ok(())
}

/// A novation leaves the obligation unbound until the peer, its original counterparty,
/// acknowledges it. The successor's own acknowledgment is `403 forbidden`, and one naming an
/// event that is not a novation is `422 unknown_target`. The commitment is unchanged.
fn novation_needs_ack(
    ctx: &CollaborationRun<'_>,
    peer: Party<'_>,
    duty: &str,
) -> Result<(), String> {
    let commitment = require_event(&read_history(ctx, ctx.writer.token)?, duty)?.clone();
    let record = successor_record(
        ctx,
        "submission:conformance-successor-novate",
        duty,
        "novate",
    );
    let novation = stored(ctx, ctx.writer, peer, &record)?;
    expect_status(
        &novation,
        "successor_event",
        &record,
        duty,
        "obligation",
        "unbound",
        "awaiting_ack",
    )?;
    let novation = novation["id"].as_str().unwrap_or_default();
    let before = read_history(ctx, peer.token)?;
    let own = ack_record(
        ctx,
        "submission:conformance-ack-own",
        ctx.writer.principal,
        novation,
    );
    expect_problem(
        post_collaboration(ctx, ctx.writer.token, own.to_string().as_bytes())?,
        StatusCode::FORBIDDEN,
        "forbidden",
    )
    .map_err(|detail| format!("an acknowledgment by the successor: {detail}"))?;
    for (index, target) in ["event:conformance-commitment-absent", duty]
        .iter()
        .enumerate()
    {
        let wrong = ack_record(
            ctx,
            &format!("submission:conformance-ack-wrong-{index}"),
            peer.principal,
            target,
        );
        expect_problem(
            post_collaboration(ctx, peer.token, wrong.to_string().as_bytes())?,
            StatusCode::UNPROCESSABLE_ENTITY,
            "unknown_target",
        )
        .map_err(|detail| format!("an acknowledgment of a non-novation: {detail}"))?;
    }
    if read_history(ctx, peer.token)? != before {
        return Err("a refused acknowledgment changed permitted history".to_owned());
    }
    let ack = ack_record(ctx, "submission:conformance-ack", peer.principal, novation);
    let event = stored(ctx, peer, ctx.writer, &ack)?;
    if event["kind"] != "successor.acknowledged" {
        return Err("an acknowledgment was not stored as successor.acknowledged".to_owned());
    }
    let expected = json!({
        "successor_ack": ack,
        "status": {
            "commitment": duty,
            "successor": ctx.writer.principal,
            "kind": "obligation",
            "binding": "bound",
            "novation": "acknowledged"
        }
    });
    if event["body"] != expected {
        return Err("an acknowledged novation should bind the successor".to_owned());
    }
    if require_event(&read_history(ctx, ctx.writer.token)?, duty)? != &commitment {
        return Err("a successor event or acknowledgment changed the commitment".to_owned());
    }
    Ok(())
}

/// Schema failures of a commitment, a successor event, or an acknowledgment are
/// `422 invalid_record` and none is stored. A successor event cannot carry its own
/// `counterparty_ack`.
fn invalid(ctx: &CollaborationRun<'_>, peer: Party<'_>) -> Result<(), String> {
    let before = read_history(ctx, ctx.writer.token)?;
    let id = "submission:conformance-commitment-invalid";
    let base = commitment_record(ctx, id, "obligation", peer.principal);
    let successor = successor_record(ctx, id, "event:conformance-commitment-absent", "accept");
    let ack = ack_record(
        ctx,
        id,
        ctx.writer.principal,
        "event:conformance-commitment-absent",
    );
    let mut records = Vec::new();
    for (template, field, value) in [
        (&base, "binds", json!("weights")),
        (&base, "kind", json!("promise")),
        (&base, "counterparty", json!("")),
        (&base, "text", json!("")),
        (&successor, "trigger", json!("upgrade")),
        (&successor, "action", json!("release")),
        (
            &successor,
            "counterparty_ack",
            json!({"from": peer.principal}),
        ),
        (&ack, "successor_event", json!("")),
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
    if read_history(ctx, ctx.writer.token)? != before {
        return Err("an invalid commitment record changed history".to_owned());
    }
    Ok(())
}

#[cfg(test)]
mod tests;
