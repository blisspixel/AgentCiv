//! Optional `collaboration.references` checks: `supersedes` and `addresses_objection` on an
//! artifact revision. The host checks target existence, visibility, and type only. These cases
//! also check that a referenced target stays readable and byte-identical; the host never hides a
//! superseded revision or marks an objection resolved.
use super::*;

pub(super) const IDS: [&str; 8] = [
    "references.supersedes",
    "references.supersedes_other_author",
    "references.addresses_objection",
    "references.withdrawn_target",
    "references.unknown_target",
    "references.wrong_type",
    "references.hidden_target",
    "references.invalid",
];
const CAPABILITY: &str = "collaboration.references";
const ARTIFACT: &str = "artifact:conformance-references";

/// One accepted record with its receipt and stored event.
struct Accepted {
    receipt: Value,
    event: Value,
}

fn advertised(world: &Value) -> bool {
    world["capabilities"]
        .as_array()
        .is_some_and(|items| items.iter().any(|item| item == CAPABILITY))
}

fn tuple(from: &str, artifact_id: &str, revision: u64) -> Value {
    json!({"from": from, "artifact_id": artifact_id, "revision": revision})
}

fn revision_record(
    ctx: &CollaborationRun<'_>,
    party: Party<'_>,
    id: &str,
    artifact: &str,
) -> Value {
    let audience = if party.principal == ctx.writer.principal {
        ctx.audience.clone()
    } else {
        vec![ctx.writer.principal.to_owned()]
    };
    artifact_submission(
        ctx.world_id,
        party.principal,
        &audience,
        id,
        artifact,
        "A reference claim recorded for conformance.",
    )
}

fn speech_record(
    ctx: &CollaborationRun<'_>,
    party: Party<'_>,
    kind: &str,
    id: &str,
    audience: &[String],
    target: &Value,
) -> Value {
    json!({
        "protocol_version": "0.1-draft",
        "type": kind,
        "id": id,
        "world": ctx.world_id,
        "from": party.principal,
        "to": audience,
        "artifact_id": target["artifact_id"],
        "target_from": target["from"],
        "revision": target["revision"],
        "body": {"text": "A concern recorded for reference checks."}
    })
}

/// Submit, then check the receipt, the stored record, that a byte-identical retry returns the
/// same receipt, and that every event the submitter saw before is unchanged afterward.
fn accept(
    ctx: &CollaborationRun<'_>,
    party: Party<'_>,
    record: &Value,
) -> Result<Accepted, String> {
    let id = record["id"].as_str().ok_or("fixture record has no id")?;
    let bytes = record.to_string().into_bytes();
    let before = read_history(ctx, party.token)?;
    let receipt = check_receipt(
        post_collaboration(ctx, party.token, &bytes)?,
        ctx.world_id,
        id,
    )?;
    let event_id = receipt["event_id"]
        .as_str()
        .ok_or("reference receipt omits event id")?;
    let after = read_history(ctx, party.token)?;
    let event = require_event(&after, event_id)?.clone();
    if record["type"] == "artifact_revision" {
        let mut stored = record.clone();
        stored["revision"] = receipt["revision"].clone();
        if event["kind"] != "artifact.recorded"
            || event["actor"] != party.principal
            || event["body"]["artifact_revision"] != stored
        {
            return Err(format!("{id} was not stored verbatim with its references"));
        }
        let retry = check_receipt(
            post_collaboration(ctx, party.token, &bytes)?,
            ctx.world_id,
            id,
        )?;
        if retry != receipt || read_history(ctx, party.token)? != after {
            return Err(format!("{id} retry changed its receipt or history"));
        }
    }
    let earlier: Vec<_> = after.iter().filter(|item| item["id"] != event_id).collect();
    if earlier.len() != before.len() || earlier.iter().zip(&before).any(|(a, b)| *a != b) {
        return Err(format!("{id} changed, hid, or reordered an earlier event"));
    }
    Ok(Accepted { receipt, event })
}

/// A rejected reference stores nothing for either party.
fn reject(
    ctx: &CollaborationRun<'_>,
    party: Party<'_>,
    record: &Value,
    code: &str,
) -> Result<(), String> {
    let watchers: Vec<_> = std::iter::once(ctx.writer).chain(ctx.peer).collect();
    let before = watchers
        .iter()
        .map(|watcher| read_history(ctx, watcher.token))
        .collect::<Result<Vec<_>, _>>()?;
    expect_problem(
        post_collaboration(ctx, party.token, record.to_string().as_bytes())?,
        StatusCode::UNPROCESSABLE_ENTITY,
        code,
    )?;
    for (watcher, earlier) in watchers.iter().zip(before) {
        if read_history(ctx, watcher.token)? != earlier {
            return Err(format!(
                "{} rejection changed permitted history",
                record["id"].as_str().unwrap_or("reference")
            ));
        }
    }
    Ok(())
}

fn require_peer<'a>(ctx: &CollaborationRun<'a>) -> Result<Party<'a>, String> {
    ctx.peer
        .ok_or_else(|| "reference checks require a distinct writing peer".to_owned())
}

pub(super) fn run(world: &Value, ctx: &CollaborationRun<'_>, cases: &mut Vec<Case>) {
    if !advertised(world) {
        cases.extend(
            IDS.map(|id| Case::skipped_optional(id, "collaboration.references is not advertised")),
        );
        return;
    }
    let base = revision_record(
        ctx,
        ctx.writer,
        "submission:conformance-references-1",
        ARTIFACT,
    );
    let base = match accept(ctx, ctx.writer, &base) {
        Ok(base) => base,
        Err(detail) => {
            cases.push(Case::failed(IDS[0], detail));
            skip_ids(cases, &IDS[1..], "reference base revision was not recorded");
            return;
        }
    };
    let target = tuple(
        ctx.writer.principal,
        ARTIFACT,
        base.receipt["revision"].as_u64().unwrap_or(1),
    );
    cases.push(result_case(IDS[0], supersedes(ctx, &target)));
    cases.push(result_case(IDS[1], other_author(ctx, &target)));
    cases.push(result_case(IDS[2], addresses(ctx, &target)));
    cases.push(result_case(IDS[3], withdrawn(ctx)));
    cases.push(result_case(IDS[4], unknown(ctx, &target)));
    cases.push(result_case(IDS[5], wrong_type(ctx, &base, &target)));
    if ctx.visibility == "members" {
        cases.push(Case::skipped_optional(
            IDS[6],
            "members visibility cannot construct a hidden target; run a separate addressed or sender_only world",
        ));
    } else {
        cases.push(result_case(IDS[6], hidden(ctx)));
    }
    cases.push(result_case(IDS[7], invalid(ctx, &target)));
}

fn supersedes(ctx: &CollaborationRun<'_>, target: &Value) -> Result<(), String> {
    let mut record = revision_record(
        ctx,
        ctx.writer,
        "submission:conformance-references-2",
        ARTIFACT,
    );
    record["supersedes"] = json!([target]);
    accept(ctx, ctx.writer, &record).map(|_| ())
}

fn other_author(ctx: &CollaborationRun<'_>, target: &Value) -> Result<(), String> {
    let peer = require_peer(ctx)?;
    let mut record = revision_record(
        ctx,
        peer,
        "submission:conformance-references-peer",
        "artifact:conformance-references-peer",
    );
    record["supersedes"] = json!([target]);
    if addressed_reader_can_see(ctx.visibility)? {
        accept(ctx, peer, &record).map(|_| ())
    } else {
        // Under sender_only the peer cannot see the writer's revision.
        reject(ctx, peer, &record, "unknown_target")
    }
}

fn addresses(ctx: &CollaborationRun<'_>, target: &Value) -> Result<(), String> {
    let own = speech_record(
        ctx,
        ctx.writer,
        "objection",
        "submission:conformance-references-own-objection",
        &ctx.audience,
        target,
    );
    let own = accept(ctx, ctx.writer, &own)?;
    let mut addressed = vec![json!({"event_id": own.receipt["event_id"]})];
    if addressed_reader_can_see(ctx.visibility)? {
        let peer = require_peer(ctx)?;
        let foreign = speech_record(
            ctx,
            peer,
            "objection",
            "submission:conformance-references-peer-objection",
            &[ctx.writer.principal.to_owned()],
            target,
        );
        addressed.push(json!({"event_id": accept(ctx, peer, &foreign)?.receipt["event_id"]}));
    }
    let mut record = revision_record(
        ctx,
        ctx.writer,
        "submission:conformance-references-3",
        ARTIFACT,
    );
    record["addresses_objection"] = json!(addressed);
    accept(ctx, ctx.writer, &record)?;
    let history = read_history(ctx, ctx.writer.token)?;
    let event = require_event(&history, own.receipt["event_id"].as_str().unwrap_or(""))?;
    if *event != own.event {
        return Err("an addressed objection changed or was marked resolved".to_owned());
    }
    Ok(())
}

fn withdrawn(ctx: &CollaborationRun<'_>) -> Result<(), String> {
    let artifact = "artifact:conformance-references-withdrawn";
    let source = revision_record(
        ctx,
        ctx.writer,
        "submission:conformance-references-w1",
        artifact,
    );
    let source = accept(ctx, ctx.writer, &source)?;
    let withdrawal = json!({
        "protocol_version": "0.1-draft",
        "type": "withdrawal",
        "id": "submission:conformance-references-withdraw",
        "world": ctx.world_id,
        "from": ctx.writer.principal,
        "artifact_id": artifact,
        "target_from": ctx.writer.principal,
        "revision": source.receipt["revision"]
    });
    check_receipt(
        post_collaboration(ctx, ctx.writer.token, withdrawal.to_string().as_bytes())?,
        ctx.world_id,
        "submission:conformance-references-withdraw",
    )?;
    let event_id = source.receipt["event_id"].as_str().unwrap_or("");
    let tombstone = require_event(&read_history(ctx, ctx.writer.token)?, event_id)?.clone();
    if tombstone["kind"] != "artifact.withdrawn" || tombstone["body"] != json!({}) {
        return Err("withdrawal did not leave a tombstone".to_owned());
    }
    let mut record = revision_record(
        ctx,
        ctx.writer,
        "submission:conformance-references-w2",
        artifact,
    );
    record["supersedes"] = json!([tuple(
        ctx.writer.principal,
        artifact,
        source.receipt["revision"].as_u64().unwrap_or(1)
    )]);
    accept(ctx, ctx.writer, &record)?;
    if *require_event(&read_history(ctx, ctx.writer.token)?, event_id)? != tombstone {
        return Err("superseding a withdrawn revision changed its tombstone".to_owned());
    }
    Ok(())
}

fn unknown(ctx: &CollaborationRun<'_>, target: &Value) -> Result<(), String> {
    let mut missing = revision_record(
        ctx,
        ctx.writer,
        "submission:conformance-references-missing",
        ARTIFACT,
    );
    let mut absent = target.clone();
    absent["revision"] = json!(99);
    missing["supersedes"] = json!([target, absent]);
    reject(ctx, ctx.writer, &missing, "unknown_target")?;
    let mut objection = revision_record(
        ctx,
        ctx.writer,
        "submission:conformance-references-no-objection",
        ARTIFACT,
    );
    objection["addresses_objection"] = json!([{"event_id": "event:conformance-references-absent"}]);
    reject(ctx, ctx.writer, &objection, "unknown_target")?;
    // A revision cannot supersede itself: its number is assigned only after acceptance.
    let artifact = "artifact:conformance-references-self";
    let mut itself = revision_record(
        ctx,
        ctx.writer,
        "submission:conformance-references-self",
        artifact,
    );
    itself["supersedes"] = json!([tuple(ctx.writer.principal, artifact, 1)]);
    reject(ctx, ctx.writer, &itself, "unknown_target")
}

fn wrong_type(ctx: &CollaborationRun<'_>, base: &Accepted, target: &Value) -> Result<(), String> {
    let mut record = revision_record(
        ctx,
        ctx.writer,
        "submission:conformance-references-kind",
        ARTIFACT,
    );
    record["addresses_objection"] = json!([{"event_id": base.receipt["event_id"]}]);
    reject(ctx, ctx.writer, &record, "unknown_target")?;
    let decline = speech_record(
        ctx,
        ctx.writer,
        "decline",
        "submission:conformance-references-decline",
        &ctx.audience,
        target,
    );
    let decline = accept(ctx, ctx.writer, &decline)?;
    record["addresses_objection"] = json!([{"event_id": decline.receipt["event_id"]}]);
    reject(ctx, ctx.writer, &record, "unknown_target")
}

fn hidden(ctx: &CollaborationRun<'_>) -> Result<(), String> {
    let peer = require_peer(ctx)?;
    let artifact = "artifact:conformance-references-hidden";
    let mut private = revision_record(
        ctx,
        ctx.writer,
        "submission:conformance-references-hidden",
        artifact,
    );
    private["to"] = json!([ctx.writer.principal]);
    let private = accept(ctx, ctx.writer, &private)?;
    let target = tuple(
        ctx.writer.principal,
        artifact,
        private.receipt["revision"].as_u64().unwrap_or(1),
    );
    let concern = speech_record(
        ctx,
        ctx.writer,
        "objection",
        "submission:conformance-references-hidden-objection",
        &[ctx.writer.principal.to_owned()],
        &target,
    );
    let concern = accept(ctx, ctx.writer, &concern)?;
    let peer_history = read_history(ctx, peer.token)?;
    if peer_history.iter().any(|event| {
        event["id"] == private.receipt["event_id"] || event["id"] == concern.receipt["event_id"]
    }) {
        return Err("writing peer can read the hidden reference targets".to_owned());
    }
    let mut record = revision_record(
        ctx,
        peer,
        "submission:conformance-references-peer-hidden",
        "artifact:conformance-references-peer-hidden",
    );
    record["to"] = json!([peer.principal]);
    record["supersedes"] = json!([target]);
    reject(ctx, peer, &record, "unknown_target")?;
    record
        .as_object_mut()
        .map(|object| object.remove("supersedes"));
    record["addresses_objection"] = json!([{"event_id": concern.receipt["event_id"]}]);
    reject(ctx, peer, &record, "unknown_target")
}

fn invalid(ctx: &CollaborationRun<'_>, target: &Value) -> Result<(), String> {
    let mut extra = target.clone();
    extra["note"] = json!("redirect");
    let mut missing = target.clone();
    missing
        .as_object_mut()
        .map(|object| object.remove("revision"));
    let many: Vec<_> = (0..17)
        .map(|index| json!({"event_id": format!("e{index}")}))
        .collect();
    let shapes = [
        ("supersedes", json!([])),
        ("supersedes", json!([target, target])),
        ("supersedes", json!([missing])),
        ("supersedes", json!([extra])),
        ("supersedes", target.clone()),
        ("addresses_objection", json!([])),
        ("addresses_objection", json!(many)),
        (
            "addresses_objection",
            json!([{"event_id": "e"}, {"event_id": "e"}]),
        ),
        ("addresses_objection", json!(["e"])),
        ("addresses_objection", json!([{"event_id": ""}])),
    ];
    for (index, (field, value)) in shapes.into_iter().enumerate() {
        let mut record = revision_record(
            ctx,
            ctx.writer,
            &format!("submission:conformance-references-invalid-{index}"),
            ARTIFACT,
        );
        record[field] = value;
        reject(ctx, ctx.writer, &record, "invalid_record")?;
    }
    Ok(())
}

#[cfg(test)]
mod tests;
