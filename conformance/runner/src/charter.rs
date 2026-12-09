//! Optional `world.charter` checks: the descriptor's digest names the bytes served at the
//! charter endpoint, any recorded digest stays fetchable, and every reader can find the
//! `charter.changed` event that matches the descriptor. The runner does not judge the text.
use sha2::{Digest, Sha256};

use super::*;

pub(super) const IDS: [&str; 3] = ["charter.descriptor", "charter.addressed", "charter.history"];
const CAPABILITY: &str = "world.charter";

fn advertised(world: &Value) -> bool {
    world["capabilities"]
        .as_array()
        .is_some_and(|items| items.iter().any(|item| item == CAPABILITY))
}

fn hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// Status, ETag, Content-Type, and body of one unauthenticated charter request.
type Fetched = (StatusCode, Option<String>, Option<String>, Vec<u8>);

/// Fetch without credentials; the charter is public to anyone who can reach discovery.
fn fetch(ctx: &CollaborationRun<'_>, url: Url) -> Result<Fetched, String> {
    let response = ctx
        .client
        .get(url)
        .send()
        .map_err(|error| format!("charter request failed: {error}"))?;
    let status = response.status();
    let header = |name: reqwest::header::HeaderName| {
        response
            .headers()
            .get(name)
            .and_then(|value| value.to_str().ok())
            .map(str::to_owned)
    };
    let etag = header(reqwest::header::ETAG);
    let media = header(CONTENT_TYPE);
    let mut bytes = Vec::new();
    response
        .take(MAX_RESPONSE_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| "charter body could not be read".to_owned())?;
    if bytes.len() as u64 > MAX_RESPONSE_BYTES {
        return Err("charter response exceeds 1 MiB runner limit".to_owned());
    }
    Ok((status, etag, media, bytes))
}

pub(super) fn run(
    world: &Value,
    discovery: &Url,
    ctx: &CollaborationRun<'_>,
    cases: &mut Vec<Case>,
) {
    if !advertised(world) {
        cases.extend(IDS.map(|id| Case::skipped_optional(id, "world.charter is not advertised")));
        return;
    }
    let url = match endpoint_url(discovery, world, "charter") {
        Ok(url) => url,
        Err(detail) => {
            cases.push(Case::failed(IDS[0], detail));
            skip_ids(cases, &IDS[1..], "charter endpoint is not usable");
            return;
        }
    };
    let pointer = &world["charter"];
    cases.push(result_case(IDS[0], descriptor(ctx, world, &url, pointer)));
    cases.push(result_case(IDS[1], addressed(ctx, &url, pointer)));
    cases.push(result_case(IDS[2], history(ctx, pointer)));
}

fn descriptor(
    ctx: &CollaborationRun<'_>,
    world: &Value,
    url: &Url,
    pointer: &Value,
) -> Result<(), String> {
    if world["authentication"]["charter"] != "none" {
        return Err("charter endpoint must be declared unauthenticated".to_owned());
    }
    let version = pointer["version"]
        .as_u64()
        .ok_or("descriptor charter omits its version")?;
    if version == 0 || pointer.get("changed_at").and_then(Value::as_str).is_none() {
        return Err("descriptor charter has no usable version or change time".to_owned());
    }
    let (status, etag, media, bytes) = fetch(ctx, url.clone())?;
    match pointer["sha256"].as_str() {
        None => {
            if status != StatusCode::NOT_FOUND {
                return Err("a removed charter is still served".to_owned());
            }
        }
        Some(sha) => {
            if status != StatusCode::OK || hex(&bytes) != sha {
                return Err("charter bytes do not match the descriptor digest".to_owned());
            }
            if etag.as_deref() != Some(&format!("\"{sha}\"")) {
                return Err("charter ETag is not the quoted digest".to_owned());
            }
            let declared = pointer["media_type"]
                .as_str()
                .ok_or("descriptor charter omits its media type")?;
            let parsed_media = media
                .as_deref()
                .and_then(|value| value.split(';').next())
                .map(str::trim);
            if !parsed_media.is_some_and(|value| value.eq_ignore_ascii_case(declared)) {
                return Err(
                    "charter Content-Type does not match the descriptor media type".to_owned(),
                );
            }
        }
    }
    Ok(())
}

fn by_digest(url: &Url, sha: &str) -> Result<Url, String> {
    let mut url = url.clone();
    url.path_segments_mut()
        .map_err(|()| "charter endpoint cannot carry a path".to_owned())?
        .extend(["sha256", sha]);
    Ok(url)
}

fn addressed(ctx: &CollaborationRun<'_>, url: &Url, pointer: &Value) -> Result<(), String> {
    if !pointer.is_object()
        || pointer["version"]
            .as_u64()
            .is_none_or(|version| version == 0)
    {
        return Err("descriptor charter is missing or has no usable version".to_owned());
    }
    let digests: Vec<&str> = [
        pointer["sha256"].as_str(),
        pointer["previous_sha256"].as_str(),
    ]
    .into_iter()
    .flatten()
    .collect();
    if digests.is_empty() && !pointer["sha256"].is_null() {
        return Err("descriptor charter omits a verifiable digest".to_owned());
    }
    for digest in digests {
        let (status, _, _, bytes) = fetch(ctx, by_digest(url, digest)?)?;
        if status != StatusCode::OK || hex(&bytes) != digest {
            return Err("a recorded charter version is not fetchable by its digest".to_owned());
        }
    }
    for unknown in ["0".repeat(64), "A".repeat(64), "abc".to_owned()] {
        let (status, _, _, _) = fetch(ctx, by_digest(url, &unknown)?)?;
        if status != StatusCode::NOT_FOUND {
            return Err("an unknown or malformed charter digest was not 404".to_owned());
        }
    }
    Ok(())
}

/// Every reader, whatever the visibility policy, finds the latest `charter.changed` event and it
/// matches the descriptor.
fn history(ctx: &CollaborationRun<'_>, pointer: &Value) -> Result<(), String> {
    let readers = [Some(ctx.writer), Some(ctx.reader), ctx.peer];
    for party in readers.into_iter().flatten() {
        let events = read_history(ctx, party.token)?;
        let latest = events
            .iter()
            .filter(|event| event["kind"] == "charter.changed")
            .max_by_key(|event| event["sequence"].as_u64().unwrap_or(0))
            .ok_or_else(|| format!("{} cannot see a charter.changed event", party.principal))?;
        let charter = &latest["body"]["charter"];
        if latest["actor"] != Value::Null
            || charter["sha256"] != pointer["sha256"]
            || charter["version"] != pointer["version"]
            || charter["previous_sha256"] != pointer["previous_sha256"]
            || latest["timestamp"] != pointer["changed_at"]
        {
            return Err(
                "the latest charter.changed event does not match the descriptor".to_owned(),
            );
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
