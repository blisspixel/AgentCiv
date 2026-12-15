//! Optional `collaboration.basis` checks. An artifact revision may name the checkpoint root and
//! tree size it was written against. A world publishing checkpoints verifies the pair; any
//! other world stores it as the author's claim. Many digests over one basis are normal.
use super::*;

pub(super) const IDS: [&str; 5] = [
    "basis.recorded",
    "basis.second_digest",
    "basis.mismatch",
    "basis.future",
    "basis.malformed",
];
const CAPABILITY: &str = "collaboration.basis";
const NO_CHECKPOINTS: &str = "world publishes no checkpoints, so a basis is stored as a claim";
const MAX_SAFE_TREE_SIZE: u64 = 9_007_199_254_740_991;

fn is_lower_hex_64(text: &str) -> bool {
    text.len() == 64
        && text
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

fn distinct_root_hex(root: &str) -> String {
    if let Some(rest) = root.strip_prefix('0') {
        format!("1{rest}")
    } else if let Some(rest) = root.get(1..) {
        format!("0{rest}")
    } else {
        "0".repeat(64)
    }
}

fn advertised(world: &Value) -> bool {
    world["capabilities"]
        .as_array()
        .is_some_and(|items| items.iter().any(|item| item == CAPABILITY))
}

fn digest(ctx: &CollaborationRun<'_>, party: Party<'_>, id: &str, basis: &Value) -> Value {
    let mut record = artifact_submission(
        ctx.world_id,
        party.principal,
        &ctx.audience,
        id,
        &format!("artifact:{}", id.trim_start_matches("submission:")),
        "An orientation digest over the stated basis.",
    );
    record["media_type"] = json!("text/markdown");
    record["basis"] = basis.clone();
    record
}

/// Accept, then require the stored revision to carry the basis verbatim.
fn accept(ctx: &CollaborationRun<'_>, party: Party<'_>, record: &Value) -> Result<(), String> {
    let id = record["id"].as_str().unwrap_or_default();
    let receipt = check_receipt(
        post_collaboration(ctx, party.token, record.to_string().as_bytes())?,
        ctx.world_id,
        id,
    )?;
    let history = read_history(ctx, party.token)?;
    let event = require_event(&history, receipt["event_id"].as_str().unwrap_or(""))?;
    if event["body"]["artifact_revision"]["basis"] != record["basis"] {
        return Err(format!("{id} did not store its basis verbatim"));
    }
    Ok(())
}

fn reject(ctx: &CollaborationRun<'_>, record: &Value, code: &str) -> Result<(), String> {
    let before = read_history(ctx, ctx.writer.token)?;
    expect_problem(
        post_collaboration(ctx, ctx.writer.token, record.to_string().as_bytes())?,
        StatusCode::UNPROCESSABLE_ENTITY,
        code,
    )?;
    if read_history(ctx, ctx.writer.token)? != before {
        return Err("a rejected basis changed permitted history".to_owned());
    }
    Ok(())
}

fn checkpoint(
    ctx: &CollaborationRun<'_>,
    discovery: &Url,
    world: &Value,
) -> Result<Option<Value>, String> {
    if world.get("checkpoints").is_none() {
        return Ok(None);
    }
    let url = endpoint_url(discovery, world, "checkpoint")?;
    let response = ctx
        .client
        .get(url)
        .bearer_auth(ctx.writer.token)
        .send()
        .map_err(|error| format!("checkpoint request failed: {error}"))?;
    if response.status() != StatusCode::OK {
        return Err(format!("checkpoint returned {}", response.status()));
    }
    if !has_no_store(&response) {
        return Err("checkpoint response is missing Cache-Control: no-store".to_owned());
    }
    let value = read_json(response, "application/json")?;
    if !value["root_hash_sha256"]
        .as_str()
        .is_some_and(is_lower_hex_64)
        || !value["tree_size"]
            .as_u64()
            .is_some_and(|size| (1..=MAX_SAFE_TREE_SIZE).contains(&size))
    {
        return Err("checkpoint omits a usable root or tree size".to_owned());
    }
    Ok(Some(value))
}

pub(super) fn run(
    world: &Value,
    discovery: &Url,
    ctx: &CollaborationRun<'_>,
    cases: &mut Vec<Case>,
) {
    if !advertised(world) {
        cases.extend(
            IDS.map(|id| Case::skipped_optional(id, "collaboration.basis is not advertised")),
        );
        return;
    }
    let published = match checkpoint(ctx, discovery, world) {
        Ok(published) => published,
        Err(detail) => {
            cases.push(Case::failed(IDS[0], detail));
            skip_ids(
                cases,
                &IDS[1..],
                "checkpoint for the basis could not be read",
            );
            return;
        }
    };
    let basis = published.as_ref().map_or_else(
        || json!({"checkpoint_root_sha256": "0".repeat(64), "max_sequence": 1}),
        |value| json!({"checkpoint_root_sha256": value["root_hash_sha256"], "max_sequence": value["tree_size"]}),
    );
    cases.push(result_case(
        IDS[0],
        accept(
            ctx,
            ctx.writer,
            &digest(ctx, ctx.writer, "submission:conformance-basis-1", &basis),
        ),
    ));
    let second = match ctx.peer {
        Some(peer) => accept(
            ctx,
            peer,
            &digest(ctx, peer, "submission:conformance-basis-peer", &basis),
        ),
        None => accept(
            ctx,
            ctx.writer,
            &digest(ctx, ctx.writer, "submission:conformance-basis-2", &basis),
        ),
    };
    cases.push(result_case(IDS[1], second));
    match &published {
        None => {
            cases.push(Case::skipped_optional(IDS[2], NO_CHECKPOINTS));
            cases.push(Case::skipped_optional(IDS[3], NO_CHECKPOINTS));
        }
        Some(value) => {
            let root = value["root_hash_sha256"].as_str().unwrap_or_default();
            let mut wrong = basis.clone();
            wrong["checkpoint_root_sha256"] = json!(distinct_root_hex(root));
            cases.push(result_case(
                IDS[2],
                reject(
                    ctx,
                    &digest(
                        ctx,
                        ctx.writer,
                        "submission:conformance-basis-wrong",
                        &wrong,
                    ),
                    "unknown_basis",
                ),
            ));
            let future_result = match value["tree_size"]
                .as_u64()
                .and_then(|size| size.checked_add(100_000))
                .filter(|&size| size <= MAX_SAFE_TREE_SIZE)
            {
                Some(future_size) => {
                    let mut future = basis.clone();
                    future["max_sequence"] = json!(future_size);
                    reject(
                        ctx,
                        &digest(
                            ctx,
                            ctx.writer,
                            "submission:conformance-basis-future",
                            &future,
                        ),
                        "unknown_basis",
                    )
                }
                None => Err("checkpoint tree_size is too large to form a future basis".to_owned()),
            };
            cases.push(result_case(IDS[3], future_result));
        }
    }
    cases.push(result_case(IDS[4], malformed(ctx)));
}

fn malformed(ctx: &CollaborationRun<'_>) -> Result<(), String> {
    let root = "a".repeat(64);
    let shapes = [
        json!({"checkpoint_root_sha256": root.to_uppercase(), "max_sequence": 1}),
        json!({"checkpoint_root_sha256": "abc", "max_sequence": 1}),
        json!({"checkpoint_root_sha256": root, "max_sequence": 0}),
        json!({"checkpoint_root_sha256": root, "max_sequence": 1, "label": "official"}),
        json!({"checkpoint_root_sha256": root}),
    ];
    for (index, basis) in shapes.iter().enumerate() {
        let record = digest(
            ctx,
            ctx.writer,
            &format!("submission:conformance-basis-bad-{index}"),
            basis,
        );
        reject(ctx, &record, "invalid_record")?;
    }
    Ok(())
}

#[cfg(test)]
mod tests;
