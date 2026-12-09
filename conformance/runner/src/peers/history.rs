//! Optional `discovery.room_key_history` check (`docs/PEER_LIST.md` section 16, *History
//! record*): every reader finds the latest `room_key.changed` operator event, it names the
//! descriptor's current room keys, and a rotation it cites matches the statements the room still
//! serves.
//!
//! The event is the host's unsigned record of its own configuration. A pass says the history
//! agrees with the descriptor and the served document, not who holds the keys. The runner sees
//! one start, so it does not test that a restart with the same keys appends nothing.
use agentciv_archive::room_key_rotation::{
    MAX_ROTATIONS_BYTES, parse_room_key_rotations, rotation_content_sha256,
};

use super::*;

pub const ROOM_KEY_HISTORY_CASES: [&str; 1] = ["peers.room_key_history"];
const CAPABILITY: &str = "discovery.room_key_history";
const ROTATIONS_CAPABILITY: &str = "discovery.room_key_rotations";
const NOT_ADVERTISED: &str =
    "discovery.room_key_history is not advertised; the room_key.changed record was not tested";

fn advertises(world: &Value, capability: &str) -> bool {
    world["capabilities"]
        .as_array()
        .is_some_and(|items| items.iter().any(|item| item == capability))
}

/// The descriptor's room key ids in increasing order, or `None` when it publishes none.
fn expected_key_ids(world: &Value) -> Result<Option<Vec<String>>, String> {
    if world.get("room_keys").is_none() {
        return Ok(None);
    }
    let mut ids = room_key_ids(world)?;
    ids.sort_unstable();
    Ok(Some(ids))
}

fn latest(events: &[Value]) -> Option<&Value> {
    events
        .iter()
        .filter(|event| event["kind"] == "room_key.changed")
        .max_by_key(|event| event["sequence"].as_u64().unwrap_or(0))
}

fn is_hex_digest(value: &Value) -> bool {
    value.as_str().is_some_and(|text| {
        text.len() == 64
            && text
                .bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
    })
}

/// The event's own shape and its agreement with the descriptor.
fn check_event(event: &Value, expected: Option<&[String]>) -> Result<(), String> {
    if !event["actor"].is_null() {
        return Err("a room_key.changed event names an actor".to_owned());
    }
    let record = &event["body"]["room_keys"];
    let named = match &record["key_ids"] {
        Value::Null => None,
        Value::Array(items) => Some(
            items
                .iter()
                .map(|item| item.as_str().map(str::to_owned))
                .collect::<Option<Vec<_>>>()
                .ok_or("room_key.changed key_ids are not strings")?,
        ),
        _ => return Err("room_key.changed has no key_ids".to_owned()),
    };
    if named.as_deref() != expected {
        return Err(
            "the latest room_key.changed event does not name the descriptor's room keys".to_owned(),
        );
    }
    if record["version"]
        .as_u64()
        .is_none_or(|version| version == 0)
    {
        return Err("room_key.changed has no usable version".to_owned());
    }
    if record["previous_key_ids"] == record["key_ids"] {
        return Err("room_key.changed records no change".to_owned());
    }
    match &record["rotation"] {
        Value::Null => Ok(()),
        rotation => {
            let first = rotation["first_sequence"].as_u64();
            let last = rotation["last_sequence"].as_u64();
            if !matches!((first, last), (Some(first), Some(last)) if first >= 1 && first <= last)
                || !is_hex_digest(&rotation["content_sha256"])
                || named.is_none()
                || record["previous_key_ids"].is_null()
            {
                return Err("room_key.changed cites a malformed rotation".to_owned());
            }
            Ok(())
        }
    }
}

fn sorted(ids: &[String]) -> Vec<String> {
    let mut ids = ids.to_vec();
    ids.sort_unstable();
    ids
}

/// The statements the event cites, held to the served document where it still holds them. An
/// operator may drop old statements, so a missing statement is reported, not failed.
fn check_cited(record: &Value, document: &str) -> Result<Value, String> {
    let parsed = parse_room_key_rotations(document)
        .map_err(|error| format!("room key rotations refused: {}", error.code()))?;
    let rotation = &record["rotation"];
    let mut checked = Vec::new();
    for rotation_entry in &parsed.rotations {
        if Some(rotation_entry.sequence) == rotation["last_sequence"].as_u64() {
            if json!(sorted(&rotation_entry.next_key_ids)) != record["key_ids"]
                || rotation_content_sha256(&parsed, rotation_entry)
                    != rotation["content_sha256"].as_str().unwrap_or_default()
            {
                return Err(
                    "the cited last statement differs from the served rotation document".to_owned(),
                );
            }
            checked.push(rotation_entry.sequence);
        }
        if Some(rotation_entry.sequence) == rotation["first_sequence"].as_u64() {
            if json!(sorted(&rotation_entry.previous_key_ids)) != record["previous_key_ids"] {
                return Err(
                    "the cited first statement does not start from the recorded previous keys"
                        .to_owned(),
                );
            }
            checked.push(rotation_entry.sequence);
        }
    }
    checked.dedup();
    Ok(json!({"rotation_cited": true, "statements_checked": checked}))
}

fn check(world: &Value, discovery: &Url, ctx: &CollaborationRun<'_>) -> Result<Value, String> {
    let expected = expected_key_ids(world)?;
    let readers = [Some(ctx.writer), Some(ctx.reader), ctx.peer];
    let mut seen: Option<Value> = None;
    for party in readers.into_iter().flatten() {
        let events = read_history(ctx, party.token)?;
        let event = latest(&events)
            .ok_or_else(|| format!("{} cannot see a room_key.changed event", party.principal))?;
        check_event(event, expected.as_deref())?;
        if seen
            .as_ref()
            .is_some_and(|earlier| earlier["id"] != event["id"])
        {
            return Err("readers see different latest room_key.changed events".to_owned());
        }
        seen = Some(event.clone());
    }
    let event = seen.ok_or("no reader was available")?;
    let record = &event["body"]["room_keys"];
    let mut evidence = json!({
        "version": record["version"],
        "rotation_cited": !record["rotation"].is_null()
    });
    if !record["rotation"].is_null() && advertises(world, ROTATIONS_CAPABILITY) {
        let url = endpoint_url(discovery, world, "room_key_rotations")?;
        let fetched = send_capped(ctx.client.get(url), MAX_ROTATIONS_BYTES)?;
        if fetched.status != StatusCode::OK {
            return Err(format!(
                "the rotation document returned HTTP {}",
                fetched.status
            ));
        }
        if fetched.body.len() > MAX_ROTATIONS_BYTES {
            return Err("the rotation document exceeds 262144 bytes".to_owned());
        }
        let media = fetched
            .media
            .as_deref()
            .and_then(|value| value.split(';').next())
            .map(str::trim);
        if !media.is_some_and(|value| value.eq_ignore_ascii_case("application/json")) {
            return Err("the rotation document Content-Type is not application/json".to_owned());
        }
        let text = std::str::from_utf8(&fetched.body)
            .map_err(|_| "the rotation document is not UTF-8".to_owned())?;
        evidence = check_cited(record, text)?;
        evidence["version"] = record["version"].clone();
    }
    Ok(evidence)
}

pub(crate) fn run(
    world: &Value,
    discovery: &Url,
    ctx: &CollaborationRun<'_>,
    cases: &mut Vec<Case>,
) {
    if !advertises(world, CAPABILITY) {
        cases.extend(ROOM_KEY_HISTORY_CASES.map(|id| Case::skipped_optional(id, NOT_ADVERTISED)));
        return;
    }
    cases.push(match check(world, discovery, ctx) {
        Ok(evidence) => {
            let mut case = Case::passed(ROOM_KEY_HISTORY_CASES[0]);
            case.evidence = Some(evidence);
            case
        }
        Err(detail) => Case::failed(ROOM_KEY_HISTORY_CASES[0], detail),
    });
}

#[cfg(test)]
mod tests;
