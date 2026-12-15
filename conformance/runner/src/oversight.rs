//! Optional `world.oversight` checks: the descriptor's digest names a valid notice served at the
//! oversight endpoint, every reader with or without a credential receives the same bytes and the
//! same descriptor pointer, any recorded digest stays fetchable, and every reader can find the
//! `oversight.changed` event that matches the descriptor. The runner does not judge whether the
//! notice is true; it checks that the notice is one constant, well-formed statement.
use std::sync::OnceLock;

use super::charter::{Document, Fetched, addressed, fetch_as, hex, history};
use super::*;

pub const OVERSIGHT_CASES: [&str; 4] = [
    "oversight.descriptor",
    "oversight.constant",
    "oversight.addressed",
    "oversight.history",
];
const CAPABILITY: &str = "world.oversight";
const NOTICE_SCHEMA: &str = include_str!("../../../schemas/oversight-notice.schema.json");
const MAX_NOTICE_BYTES: usize = 4_096;
const OVERSIGHT: Document = Document {
    name: "oversight",
    event_kind: "oversight.changed",
};

fn advertised(world: &Value) -> bool {
    world["capabilities"]
        .as_array()
        .is_some_and(|items| items.iter().any(|item| item == CAPABILITY))
}

pub(super) fn run(
    world: &Value,
    discovery: &Url,
    ctx: &CollaborationRun<'_>,
    cases: &mut Vec<Case>,
) {
    if !advertised(world) {
        cases.extend(
            OVERSIGHT_CASES
                .map(|id| Case::skipped_optional(id, "world.oversight is not advertised")),
        );
        return;
    }
    let url = match endpoint_url(discovery, world, "oversight") {
        Ok(url) => url,
        Err(detail) => {
            cases.push(Case::failed(OVERSIGHT_CASES[0], detail));
            skip_ids(
                cases,
                &OVERSIGHT_CASES[1..],
                "oversight endpoint is not usable",
            );
            return;
        }
    };
    let pointer = &world["oversight"];
    cases.push(result_case(
        OVERSIGHT_CASES[0],
        descriptor(ctx, world, &url, pointer),
    ));
    cases.push(result_case(
        OVERSIGHT_CASES[1],
        constant(ctx, discovery, &url, pointer),
    ));
    cases.push(result_case(
        OVERSIGHT_CASES[2],
        addressed(ctx, &url, pointer, &OVERSIGHT),
    ));
    cases.push(result_case(
        OVERSIGHT_CASES[3],
        history(ctx, pointer, &OVERSIGHT),
    ));
}

fn notice_validator() -> &'static jsonschema::Validator {
    static VALIDATOR: OnceLock<jsonschema::Validator> = OnceLock::new();
    VALIDATOR.get_or_init(|| {
        let schema: Value =
            serde_json::from_str(NOTICE_SCHEMA).expect("bundled oversight-notice schema parses");
        jsonschema::options()
            .should_validate_formats(true)
            .build(&schema)
            .expect("bundled oversight-notice schema compiles")
    })
}

/// Whether `bytes` are one notice: at most 4096 bytes of UTF-8 JSON without duplicate keys that
/// the notice schema accepts.
fn valid_notice(bytes: &[u8]) -> bool {
    if bytes.len() > MAX_NOTICE_BYTES {
        return false;
    }
    let Ok(text) = std::str::from_utf8(bytes) else {
        return false;
    };
    let Ok(notice) = agentciv_archive::parse_unique(text) else {
        return false;
    };
    notice_validator().is_valid(&notice)
}

fn descriptor(
    ctx: &CollaborationRun<'_>,
    world: &Value,
    url: &Url,
    pointer: &Value,
) -> Result<(), String> {
    if world["authentication"]["oversight"] != "none" {
        return Err("oversight endpoint must be declared unauthenticated".to_owned());
    }
    let version = pointer["version"]
        .as_u64()
        .ok_or("descriptor oversight omits its version")?;
    if version == 0 || pointer.get("changed_at").and_then(Value::as_str).is_none() {
        return Err("descriptor oversight has no usable version or change time".to_owned());
    }
    let (status, etag, media, bytes) = fetch_as(ctx, url.clone(), None)?;
    let Some(sha) = pointer["sha256"].as_str() else {
        return if status == StatusCode::NOT_FOUND {
            Ok(())
        } else {
            Err("a removed oversight notice is still served".to_owned())
        };
    };
    if status != StatusCode::OK || hex(&bytes) != sha {
        return Err("oversight bytes do not match the descriptor digest".to_owned());
    }
    if etag.as_deref() != Some(&format!("\"{sha}\"")) {
        return Err("oversight ETag is not the quoted digest".to_owned());
    }
    let parsed_media = media
        .as_deref()
        .and_then(|value| value.split(';').next())
        .map(str::trim);
    if !parsed_media.is_some_and(|value| value.eq_ignore_ascii_case("application/json")) {
        return Err("oversight Content-Type is not application/json".to_owned());
    }
    if !valid_notice(&bytes) {
        return Err("served oversight notice is not a valid agentciv-oversight-notice".to_owned());
    }
    Ok(())
}

/// The writer, the read-only reader, the peer when given, and an unauthenticated request all
/// receive the same status, `ETag`, and bytes, and the same descriptor pointer.
fn constant(
    ctx: &CollaborationRun<'_>,
    discovery: &Url,
    url: &Url,
    pointer: &Value,
) -> Result<(), String> {
    let baseline = fetch_as(ctx, url.clone(), None)?;
    let readers = [Some(ctx.writer), Some(ctx.reader), ctx.peer];
    for party in readers.into_iter().flatten() {
        let seen: Fetched = fetch_as(ctx, url.clone(), Some(party.token))?;
        if seen.0 != baseline.0 || seen.1 != baseline.1 || seen.3 != baseline.3 {
            return Err(format!(
                "{} received a different oversight notice than an unauthenticated reader",
                party.principal
            ));
        }
        let response = ctx
            .client
            .get(discovery.clone())
            .bearer_auth(party.token)
            .send()
            .map_err(|error| format!("discovery request failed: {error}"))?;
        if response.status() != StatusCode::OK {
            return Err(format!("discovery returned HTTP {}", response.status()));
        }
        let described = read_json(response, "application/json")?;
        if described["oversight"] != *pointer {
            return Err(format!(
                "{} received a different oversight pointer in discovery",
                party.principal
            ));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
