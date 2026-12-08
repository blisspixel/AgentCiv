//! Conditional submit checks bound to a validated caller prefix over the public interface.
use super::*;

const IDS: [&str; 7] = [
    "conditional_submit.baseline",
    "conditional_submit.retry",
    "conditional_submit.append",
    "conditional_submit.malformed",
    "conditional_submit.cursor_expired",
    "conditional_submit.hidden",
    "conditional_submit.withdrawal",
];

fn latest_prefix(ctx: &CollaborationRun<'_>) -> Result<(String, String), String> {
    let mut cursor: Option<String> = None;
    for _ in 0..16 {
        let mut url = ctx.events.clone();
        url.query_pairs_mut().append_pair("prefix", "validate");
        if let Some(after) = cursor.as_deref() {
            url.query_pairs_mut().append_pair("after", after);
        }
        let response = ctx
            .client
            .get(url)
            .bearer_auth(ctx.writer.token)
            .send()
            .map_err(|_| "conditional submit prefix read failed")?;
        if response.status() != StatusCode::OK || !has_no_store(&response) {
            return Err("conditional submit prefix page was not a private 200 response".into());
        }
        let value = read_json(response, "application/json")?;
        cursor = value["next_cursor"].as_str().map(str::to_owned);
        if value["has_more"] == false {
            let Some(sha) = value["prefix_sha256"].as_str().map(str::to_owned) else {
                return Err("prefix_sha256 missing from validated page".into());
            };
            let Some(cur) = cursor else {
                return Err("next_cursor missing from validated page".into());
            };
            return Ok((sha, cur));
        }
    }
    Err("prefix traversal did not reach the tail within 16 pages".into())
}

fn post_conditional(
    client: &Client,
    url: &Url,
    token: &str,
    body: &[u8],
    headers: &[(&str, &str)],
) -> Result<Response, String> {
    let mut request = client
        .post(url.clone())
        .bearer_auth(token)
        .header(CONTENT_TYPE, "application/json")
        .body(body.to_vec());
    for (name, value) in headers {
        request = request.header(*name, *value);
    }
    request
        .send()
        .map_err(|_| "conditional submit request failed".to_owned())
}

fn expect_basis_changed(response: Response, token: &str) -> Result<(), String> {
    if response.status() != StatusCode::PRECONDITION_FAILED || !has_no_store(&response) {
        return Err(format!(
            "expected 412 with Cache-Control: no-store, got {}",
            response.status()
        ));
    }
    let problem = read_json(response, "application/problem+json")?;
    if contains_secret(&problem.to_string(), &[token]) {
        return Err("basis_changed reflected credential".into());
    }
    validate(PROBLEM_SCHEMA, &problem)?;
    if problem["status"] != 412 || problem["code"] != "basis_changed" {
        return Err("problem body did not report 412 basis_changed".into());
    }
    for forbidden in ["events", "sequence", "count", "tail", "next_cursor"] {
        if problem.get(forbidden).is_some() {
            return Err(format!("basis_changed leaked forbidden field {forbidden}"));
        }
    }
    Ok(())
}

pub(super) fn run(world: &Value, ctx: &CollaborationRun<'_>, submit: &Url, cases: &mut Vec<Case>) {
    if !world["capabilities"]
        .as_array()
        .is_some_and(|items| items.iter().any(|item| item == "submit.prefix.condition"))
    {
        cases.extend(
            IDS.map(|id| Case::skipped_optional(id, "conditional submit is not advertised")),
        );
        return;
    }
    let outcome = exercise(ctx, submit, cases);
    if let Err(detail) = outcome {
        if let Some(id) = IDS
            .iter()
            .find(|id| !cases.iter().any(|case| case.id == **id))
        {
            cases.push(Case::failed(id, detail));
        }
        for id in IDS {
            if !cases.iter().any(|case| case.id == id) {
                cases.push(Case::skipped(id, "earlier conditional submit check failed"));
            }
        }
    }
}

fn exercise(ctx: &CollaborationRun<'_>, submit: &Url, cases: &mut Vec<Case>) -> Result<(), String> {
    let (sha, cursor) = latest_prefix(ctx)?;
    let baseline_msg = json!({
        "protocol_version": "0.1-draft",
        "type": "message",
        "id": "message:cond-baseline",
        "world": ctx.world_id,
        "from": ctx.writer.principal,
        "to": ctx.audience,
        "body": {"text": "Conditional submit baseline."}
    });
    let baseline_bytes = baseline_msg.to_string().into_bytes();
    let cond_headers = [
        ("AgentCiv-If-Prefix-Sha256", sha.as_str()),
        ("AgentCiv-If-Prefix-Cursor", cursor.as_str()),
    ];
    let receipt = check_receipt(
        post_conditional(
            ctx.client,
            submit,
            ctx.writer.token,
            &baseline_bytes,
            &cond_headers,
        )?,
        ctx.world_id,
        "message:cond-baseline",
    )?;
    cases.push(Case::passed(IDS[0]));

    // Byte-identical retry inside retry window must return the original receipt even after prefix changed.
    let retry_receipt = check_receipt(
        post_conditional(
            ctx.client,
            submit,
            ctx.writer.token,
            &baseline_bytes,
            &cond_headers,
        )?,
        ctx.world_id,
        "message:cond-baseline",
    )?;
    if retry_receipt != receipt {
        return Err("conditional retry did not return the original receipt".into());
    }
    cases.push(Case::passed(IDS[1]));

    // Stale prefix with a new record ID must fail with 412 basis_changed and no leakage.
    let stale_msg = json!({
        "protocol_version": "0.1-draft",
        "type": "message",
        "id": "message:cond-stale-append",
        "world": ctx.world_id,
        "from": ctx.writer.principal,
        "to": ctx.audience,
        "body": {"text": "Stale conditional submit."}
    });
    expect_basis_changed(
        post_conditional(
            ctx.client,
            submit,
            ctx.writer.token,
            stale_msg.to_string().as_bytes(),
            &cond_headers,
        )?,
        ctx.writer.token,
    )?;
    cases.push(Case::passed(IDS[2]));

    // Malformed conditional headers must fail with 400 invalid_prefix_condition.
    let malformed_msg = json!({
        "protocol_version": "0.1-draft",
        "type": "message",
        "id": "message:cond-malformed",
        "world": ctx.world_id,
        "from": ctx.writer.principal,
        "to": ctx.audience,
        "body": {"text": "Malformed conditional submit."}
    });
    let malformed_bytes = malformed_msg.to_string().into_bytes();
    expect_problem(
        post_conditional(
            ctx.client,
            submit,
            ctx.writer.token,
            &malformed_bytes,
            &[("AgentCiv-If-Prefix-Sha256", sha.as_str())],
        )?,
        StatusCode::BAD_REQUEST,
        "invalid_prefix_condition",
    )?;
    let upper_sha = sha.to_uppercase();
    expect_problem(
        post_conditional(
            ctx.client,
            submit,
            ctx.writer.token,
            &malformed_bytes,
            &[
                ("AgentCiv-If-Prefix-Sha256", upper_sha.as_str()),
                ("AgentCiv-If-Prefix-Cursor", cursor.as_str()),
            ],
        )?,
        StatusCode::BAD_REQUEST,
        "invalid_prefix_condition",
    )?;
    cases.push(Case::passed(IDS[3]));

    // Unknown cursor must fail with 410 cursor_expired.
    expect_problem(
        post_conditional(
            ctx.client,
            submit,
            ctx.writer.token,
            &malformed_bytes,
            &[
                ("AgentCiv-If-Prefix-Sha256", sha.as_str()),
                ("AgentCiv-If-Prefix-Cursor", "unknown-conditional-cursor"),
            ],
        )?,
        StatusCode::GONE,
        "cursor_expired",
    )?;
    cases.push(Case::passed(IDS[4]));

    // Hidden-only append must not conflict when visibility restricts peer activity.
    if ctx.visibility == "members" {
        cases.push(Case::skipped_optional(
            IDS[5],
            "this setup has no hidden peer event",
        ));
    } else if ctx.peer.is_none() {
        cases.push(Case::skipped(IDS[5], MISSING_PEER));
    } else {
        let (fresh_sha, fresh_cursor) = latest_prefix(ctx)?;
        let peer = ctx.peer.as_ref().ok_or("peer missing")?;
        let hidden = json!({
            "protocol_version": "0.1-draft",
            "type": "message",
            "id": "message:cond-hidden-peer",
            "world": ctx.world_id,
            "from": peer.principal,
            "to": [peer.principal],
            "body": {"text": "Hidden peer event must not conflict."}
        });
        check_receipt(
            post_conditional(
                ctx.client,
                submit,
                peer.token,
                hidden.to_string().as_bytes(),
                &[],
            )?,
            ctx.world_id,
            "message:cond-hidden-peer",
        )?;
        let after_hidden = json!({
            "protocol_version": "0.1-draft",
            "type": "message",
            "id": "message:cond-after-hidden",
            "world": ctx.world_id,
            "from": ctx.writer.principal,
            "to": ctx.audience,
            "body": {"text": "Conditional submit succeeds past hidden peer event."}
        });
        check_receipt(
            post_conditional(
                ctx.client,
                submit,
                ctx.writer.token,
                after_hidden.to_string().as_bytes(),
                &[
                    ("AgentCiv-If-Prefix-Sha256", fresh_sha.as_str()),
                    ("AgentCiv-If-Prefix-Cursor", fresh_cursor.as_str()),
                ],
            )?,
            ctx.world_id,
            "message:cond-after-hidden",
        )?;
        cases.push(Case::passed(IDS[5]));
    }

    // Earlier withdrawal must invalidate the saved prefix and fail conditional submit with 412 basis_changed.
    let artifact = artifact_submission(
        ctx.world_id,
        ctx.writer.principal,
        &ctx.audience,
        "submission:cond-withdraw-target",
        "artifact:cond-withdraw",
        "Artifact that will be withdrawn before conditional submit.",
    );
    check_receipt(
        post_collaboration(ctx, ctx.writer.token, artifact.to_string().as_bytes())?,
        ctx.world_id,
        "submission:cond-withdraw-target",
    )?;
    let (before_withdraw_sha, before_withdraw_cursor) = latest_prefix(ctx)?;
    let withdrawal = json!({
        "protocol_version": "0.1-draft",
        "type": "withdrawal",
        "id": "withdrawal:cond-withdraw-target",
        "world": ctx.world_id,
        "from": ctx.writer.principal,
        "target_from": ctx.writer.principal,
        "artifact_id": "artifact:cond-withdraw",
        "revision": 1
    });
    check_receipt(
        post_collaboration(ctx, ctx.writer.token, withdrawal.to_string().as_bytes())?,
        ctx.world_id,
        "withdrawal:cond-withdraw-target",
    )?;
    let after_withdraw_msg = json!({
        "protocol_version": "0.1-draft",
        "type": "message",
        "id": "message:cond-after-withdraw",
        "world": ctx.world_id,
        "from": ctx.writer.principal,
        "to": ctx.audience,
        "body": {"text": "Should fail after withdrawal."}
    });
    expect_basis_changed(
        post_conditional(
            ctx.client,
            submit,
            ctx.writer.token,
            after_withdraw_msg.to_string().as_bytes(),
            &[
                ("AgentCiv-If-Prefix-Sha256", before_withdraw_sha.as_str()),
                ("AgentCiv-If-Prefix-Cursor", before_withdraw_cursor.as_str()),
            ],
        )?,
        ctx.writer.token,
    )?;
    cases.push(Case::passed(IDS[6]));
    Ok(())
}
