//! Optional `events.changes` checks: the ordered change stream. A reader that polls `/events`
//! after a boundary never sees a later withdrawal of an older event; `/changes` must show it,
//! with the same event id, sequence, and timestamp, and must never replay withdrawn content.
use super::*;

pub(super) const IDS: [&str; 6] = [
    "changes.withdrawal_after_cursor",
    "changes.order",
    "changes.retry_no_duplicate",
    "changes.pagination",
    "changes.cursor_errors",
    "changes.hidden",
];
const CAPABILITY: &str = "events.changes";
const CHANGE_PAGE_SCHEMA: &str = include_str!("../../../schemas/change-page.schema.json");
const ARTIFACT: &str = "artifact:conformance-changes";
const MAX_PAGES: usize = 32;

fn advertised(world: &Value) -> bool {
    world["capabilities"]
        .as_array()
        .is_some_and(|items| items.iter().any(|item| item == CAPABILITY))
}

fn get(
    ctx: &CollaborationRun<'_>,
    url: &Url,
    token: Option<&str>,
    after: Option<&str>,
) -> Result<Response, String> {
    let mut url = url.clone();
    if let Some(after) = after {
        url.query_pairs_mut().append_pair("after", after);
    }
    let mut request = ctx.client.get(url);
    if let Some(token) = token {
        request = request.bearer_auth(token);
    }
    request
        .send()
        .map_err(|error| format!("change stream request failed: {error}"))
}

fn page(
    ctx: &CollaborationRun<'_>,
    url: &Url,
    token: &str,
    after: Option<&str>,
) -> Result<Value, String> {
    let response = get(ctx, url, Some(token), after)?;
    if response.status() != StatusCode::OK || !has_no_store(&response) {
        return Err(format!(
            "change page was not a private 200 response: {}",
            response.status()
        ));
    }
    let value = read_json(response, "application/json")?;
    validate(CHANGE_PAGE_SCHEMA, &value)?;
    if value["world"] != ctx.world_id {
        return Err("change page names a different world".to_owned());
    }
    Ok(value)
}

fn entries(value: &Value) -> Vec<Value> {
    value["changes"].as_array().cloned().unwrap_or_default()
}

fn cursor(value: &Value) -> String {
    value["next_cursor"].as_str().unwrap_or_default().to_owned()
}

/// Follow the stream to its current end from `after`, returning every entry and the final cursor.
fn traverse(
    ctx: &CollaborationRun<'_>,
    url: &Url,
    token: &str,
    after: Option<&str>,
) -> Result<(Vec<Value>, String), String> {
    let mut after = after.map(str::to_owned);
    let mut collected = Vec::new();
    for _ in 0..MAX_PAGES {
        let value = page(ctx, url, token, after.as_deref())?;
        collected.extend(entries(&value));
        let next = cursor(&value);
        if value["has_more"] != true {
            return Ok((collected, next));
        }
        if after.as_deref() == Some(next.as_str()) {
            return Err("change cursor did not advance".to_owned());
        }
        after = Some(next);
    }
    Err("change stream exceeded the runner page cap".to_owned())
}

fn revision(ctx: &CollaborationRun<'_>, id: &str, to: &[String]) -> Result<Value, String> {
    let record = artifact_submission(
        ctx.world_id,
        ctx.writer.principal,
        to,
        id,
        ARTIFACT,
        "A revision for change stream checks.",
    );
    check_receipt(
        post_collaboration(ctx, ctx.writer.token, record.to_string().as_bytes())?,
        ctx.world_id,
        id,
    )
}

fn withdraw(ctx: &CollaborationRun<'_>, id: &str, receipt: &Value) -> Result<Vec<u8>, String> {
    let body = json!({
        "protocol_version": "0.1-draft",
        "type": "withdrawal",
        "id": id,
        "world": ctx.world_id,
        "from": ctx.writer.principal,
        "artifact_id": ARTIFACT,
        "target_from": ctx.writer.principal,
        "revision": receipt["revision"]
    })
    .to_string()
    .into_bytes();
    check_receipt(
        post_collaboration(ctx, ctx.writer.token, &body)?,
        ctx.world_id,
        id,
    )?;
    Ok(body)
}

pub(super) fn run(
    world: &Value,
    discovery: &Url,
    ctx: &CollaborationRun<'_>,
    cases: &mut Vec<Case>,
) {
    if !advertised(world) {
        cases.extend(IDS.map(|id| Case::skipped_optional(id, "events.changes is not advertised")));
        return;
    }
    let url = match endpoint_url(discovery, world, "changes") {
        Ok(url) => url,
        Err(detail) => {
            cases.push(Case::failed(IDS[0], detail));
            skip_ids(cases, &IDS[1..], "change stream endpoint is not usable");
            return;
        }
    };
    let withdrawal = withdrawal_after_cursor(ctx, &url);
    let prepared = withdrawal.as_ref().ok().cloned();
    cases.push(result_case(IDS[0], withdrawal.map(|_| ())));
    let Some((withdrawn_event, withdrawal_bytes, end)) = prepared else {
        skip_ids(cases, &IDS[1..3], "withdrawal change was not observed");
        cases.push(result_case(IDS[3], pagination(ctx, &url)));
        cases.push(result_case(IDS[4], cursor_errors(ctx, &url)));
        push_hidden(ctx, &url, cases);
        return;
    };
    cases.push(result_case(IDS[1], order(ctx, &url, &withdrawn_event)));
    cases.push(result_case(
        IDS[2],
        retry_no_duplicate(ctx, &url, &withdrawal_bytes, &end),
    ));
    cases.push(result_case(IDS[3], pagination(ctx, &url)));
    cases.push(result_case(IDS[4], cursor_errors(ctx, &url)));
    push_hidden(ctx, &url, cases);
}

fn push_hidden(ctx: &CollaborationRun<'_>, url: &Url, cases: &mut Vec<Case>) {
    if ctx.visibility == "members" {
        cases.push(Case::skipped_optional(
            IDS[5],
            "members visibility cannot construct a hidden change; run a separate addressed or sender_only world",
        ));
    } else {
        cases.push(result_case(IDS[5], hidden(ctx, url)));
    }
}

/// Record a revision, take both cursors, withdraw, then compare the two feeds.
fn withdrawal_after_cursor(
    ctx: &CollaborationRun<'_>,
    url: &Url,
) -> Result<(Value, Vec<u8>, String), String> {
    let receipt = revision(ctx, "submission:conformance-changes-1", &ctx.audience)?;
    let event_id = receipt["event_id"]
        .as_str()
        .ok_or("receipt omits event id")?
        .to_owned();
    let original = require_event(&read_history(ctx, ctx.writer.token)?, &event_id)?.clone();
    let (_, change_cursor) = traverse(ctx, url, ctx.writer.token, None)?;
    let (_, event_cursor) = read_event_tail(ctx)?;
    let bytes = withdraw(ctx, "submission:conformance-changes-withdraw", &receipt)?;
    let events = check_page(
        read_events(
            ctx.client,
            ctx.events,
            ctx.writer.token,
            Some(&event_cursor),
        )?,
        ctx.world_id,
    )?;
    if events["events"]
        .as_array()
        .is_some_and(|items| items.iter().any(|event| event["id"] == event_id))
    {
        return Err("events after the cursor re-delivered the withdrawn event".to_owned());
    }
    let (after, end) = traverse(ctx, url, ctx.writer.token, Some(&change_cursor))?;
    let found: Vec<_> = after
        .iter()
        .filter(|entry| entry["event"]["id"] == event_id.as_str())
        .collect();
    let [entry] = found.as_slice() else {
        return Err(
            "change stream did not report the withdrawal exactly once after the cursor".to_owned(),
        );
    };
    let event = &entry["event"];
    if entry["change"] != "withdrawn"
        || event["sequence"] != original["sequence"]
        || event["timestamp"] != original["timestamp"]
        || event["kind"] != "artifact.withdrawn"
        || event["body"] != json!({})
    {
        return Err(
            "withdrawn change does not keep the event id, sequence, timestamp, and empty body"
                .to_owned(),
        );
    }
    Ok((event.clone(), bytes, end))
}

/// Follow `/events` to its tail and return the final cursor.
fn read_event_tail(ctx: &CollaborationRun<'_>) -> Result<(Vec<Value>, String), String> {
    let mut after: Option<String> = None;
    let mut collected = Vec::new();
    for _ in 0..MAX_PAGES {
        let value = check_page(
            read_events(ctx.client, ctx.events, ctx.writer.token, after.as_deref())?,
            ctx.world_id,
        )?;
        collected.extend(value["events"].as_array().cloned().unwrap_or_default());
        let next = value["next_cursor"].as_str().unwrap_or_default().to_owned();
        if value["has_more"] != true {
            return Ok((collected, next));
        }
        after = Some(next);
    }
    Err("event history exceeded the runner page cap".to_owned())
}

/// The full stream holds a `recorded` entry before the `withdrawn` entry for that event, every
/// entry shows the event's current representation, and recorded entries rise in sequence.
fn order(ctx: &CollaborationRun<'_>, url: &Url, withdrawn: &Value) -> Result<(), String> {
    let (all, _) = traverse(ctx, url, ctx.writer.token, None)?;
    let positions: Vec<_> = all
        .iter()
        .enumerate()
        .filter(|(_, entry)| entry["event"]["id"] == withdrawn["id"])
        .map(|(index, entry)| (index, entry["change"].clone(), entry["event"].clone()))
        .collect();
    match positions.as_slice() {
        [(first, recorded, a), (second, removed, b)]
            if first < second && recorded == "recorded" && removed == "withdrawn" && a == withdrawn && b == withdrawn => {}
        _ => return Err("withdrawn event is not one recorded entry followed by one withdrawn entry, both showing the tombstone".to_owned()),
    }
    let mut previous = 0;
    for entry in all.iter().filter(|entry| entry["change"] == "recorded") {
        let sequence = entry["event"]["sequence"]
            .as_u64()
            .ok_or("entry sequence missing")?;
        if sequence <= previous {
            return Err("recorded entries do not rise in event sequence".to_owned());
        }
        previous = sequence;
    }
    let current = read_history(ctx, ctx.writer.token)?;
    for entry in &all {
        let event = require_event(&current, entry["event"]["id"].as_str().unwrap_or(""))?;
        if *event != entry["event"] {
            return Err(
                "a change entry does not show the event's current representation".to_owned(),
            );
        }
    }
    Ok(())
}

fn retry_no_duplicate(
    ctx: &CollaborationRun<'_>,
    url: &Url,
    bytes: &[u8],
    end: &str,
) -> Result<(), String> {
    check_receipt(
        post_collaboration(ctx, ctx.writer.token, bytes)?,
        ctx.world_id,
        "submission:conformance-changes-withdraw",
    )?;
    let (after, next) = traverse(ctx, url, ctx.writer.token, Some(end))?;
    if !after.is_empty() || next != end {
        return Err("a byte-identical withdrawal retry added a change".to_owned());
    }
    Ok(())
}

/// Pages stay within 100 entries and never repeat an (event, change) pair across a traversal.
fn pagination(ctx: &CollaborationRun<'_>, url: &Url) -> Result<(), String> {
    let mut after: Option<String> = None;
    let mut seen = std::collections::HashSet::new();
    for _ in 0..MAX_PAGES {
        let value = page(ctx, url, ctx.writer.token, after.as_deref())?;
        if value["changes"]
            .as_array()
            .is_some_and(|items| items.len() > 100)
        {
            return Err("change page exceeded 100 entries".to_owned());
        }
        for entry in entries(&value) {
            let key = (
                entry["event"]["id"].to_string(),
                entry["change"].to_string(),
            );
            if !seen.insert(key) {
                return Err("change stream repeated an entry across pages".to_owned());
            }
        }
        if value["has_more"] != true {
            return Ok(());
        }
        after = Some(cursor(&value));
    }
    Err("change stream exceeded the runner page cap".to_owned())
}

fn cursor_errors(ctx: &CollaborationRun<'_>, url: &Url) -> Result<(), String> {
    let unauthenticated = get(ctx, url, None, None)?;
    if unauthenticated.status() != StatusCode::UNAUTHORIZED {
        return Err(format!(
            "unauthenticated change read returned {}",
            unauthenticated.status()
        ));
    }
    for after in ["", "conformance-unknown-change-cursor"] {
        expect_problem(
            get(ctx, url, Some(ctx.writer.token), Some(after))?,
            StatusCode::BAD_REQUEST,
            "invalid_cursor",
        )?;
    }
    let (_, change_cursor) = traverse(ctx, url, ctx.writer.token, None)?;
    let (_, event_cursor) = read_event_tail(ctx)?;
    expect_problem(
        get(ctx, url, Some(ctx.writer.token), Some(&event_cursor))?,
        StatusCode::BAD_REQUEST,
        "invalid_cursor",
    )?;
    expect_problem(
        read_events(
            ctx.client,
            ctx.events,
            ctx.writer.token,
            Some(&change_cursor),
        )?,
        StatusCode::BAD_REQUEST,
        "invalid_cursor",
    )?;
    expect_problem(
        get(ctx, url, Some(ctx.reader.token), Some(&change_cursor))?,
        StatusCode::FORBIDDEN,
        "forbidden",
    )
}

fn hidden(ctx: &CollaborationRun<'_>, url: &Url) -> Result<(), String> {
    let peer = ctx
        .peer
        .ok_or("hidden change case requires a distinct writing peer")?;
    let (_, start) = traverse(ctx, url, peer.token, None)?;
    let receipt = check_receipt(
        post_collaboration(
            ctx,
            ctx.writer.token,
            artifact_submission(
                ctx.world_id,
                ctx.writer.principal,
                &[ctx.writer.principal.to_owned()],
                "submission:conformance-changes-hidden",
                "artifact:conformance-changes-hidden",
                "Private revision for change stream checks.",
            )
            .to_string()
            .as_bytes(),
        )?,
        ctx.world_id,
        "submission:conformance-changes-hidden",
    )?;
    let body = json!({
        "protocol_version": "0.1-draft", "type": "withdrawal", "id": "submission:conformance-changes-hidden-withdraw",
        "world": ctx.world_id, "from": ctx.writer.principal, "artifact_id": "artifact:conformance-changes-hidden",
        "target_from": ctx.writer.principal, "revision": receipt["revision"]
    });
    check_receipt(
        post_collaboration(ctx, ctx.writer.token, body.to_string().as_bytes())?,
        ctx.world_id,
        "submission:conformance-changes-hidden-withdraw",
    )?;
    let (after, end) = traverse(ctx, url, peer.token, Some(&start))?;
    if !after.is_empty() || end != start {
        return Err("a hidden change appeared or changed the peer's change cursor".to_owned());
    }
    Ok(())
}

#[cfg(test)]
mod tests;
