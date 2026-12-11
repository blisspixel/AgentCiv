//! Optional `world.charter` checks: the descriptor's digest names the bytes served at the
//! charter endpoint, any recorded digest stays fetchable, and every reader can find the
//! `charter.changed` event that matches the descriptor. The runner does not judge the text.
//! The fetch, digest, and history checks are shared with the `world.oversight` cases, which
//! read a content-addressed document the same way.
use sha2::{Digest, Sha256};

use super::*;

pub(super) const IDS: [&str; 3] = ["charter.descriptor", "charter.addressed", "charter.history"];
const CAPABILITY: &str = "world.charter";

/// One content-addressed operator document the runner reads.
pub(super) struct Document {
    /// The endpoint, descriptor member, and event body member name.
    pub(super) name: &'static str,
    pub(super) event_kind: &'static str,
}

const CHARTER: Document = Document {
    name: "charter",
    event_kind: "charter.changed",
};

fn advertised(world: &Value) -> bool {
    world["capabilities"]
        .as_array()
        .is_some_and(|items| items.iter().any(|item| item == CAPABILITY))
}

pub(super) fn hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// Status, ETag, Content-Type, and body of one document request.
pub(super) type Fetched = (StatusCode, Option<String>, Option<String>, Vec<u8>);

/// Fetch without credentials; the charter is public to anyone who can reach discovery.
fn fetch(ctx: &CollaborationRun<'_>, url: Url) -> Result<Fetched, String> {
    fetch_as(ctx, url, None)
}

/// Fetch with an optional bearer credential, which a document endpoint must ignore.
pub(super) fn fetch_as(
    ctx: &CollaborationRun<'_>,
    url: Url,
    token: Option<&str>,
) -> Result<Fetched, String> {
    let request = ctx.client.get(url);
    let request = match token {
        Some(token) => request.bearer_auth(token),
        None => request,
    };
    let response = request
        .send()
        .map_err(|error| format!("document request failed: {error}"))?;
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
        .map_err(|_| "document body could not be read".to_owned())?;
    if bytes.len() as u64 > MAX_RESPONSE_BYTES {
        return Err("document response exceeds 1 MiB runner limit".to_owned());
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
    cases.push(result_case(IDS[1], addressed(ctx, &url, pointer, &CHARTER)));
    cases.push(result_case(IDS[2], history(ctx, pointer, &CHARTER)));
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
        .map_err(|()| "document endpoint cannot carry a path".to_owned())?
        .extend(["sha256", sha]);
    Ok(url)
}

/// Every digest the descriptor names is fetchable with matching bytes; unknown, uppercase, and
/// short digests are `404`.
pub(super) fn addressed(
    ctx: &CollaborationRun<'_>,
    url: &Url,
    pointer: &Value,
    document: &Document,
) -> Result<(), String> {
    let name = document.name;
    if !pointer.is_object()
        || pointer["version"]
            .as_u64()
            .is_none_or(|version| version == 0)
    {
        return Err(format!(
            "descriptor {name} is missing or has no usable version"
        ));
    }
    let digests: Vec<&str> = [
        pointer["sha256"].as_str(),
        pointer["previous_sha256"].as_str(),
    ]
    .into_iter()
    .flatten()
    .collect();
    if digests.is_empty() && !pointer["sha256"].is_null() {
        return Err(format!("descriptor {name} omits a verifiable digest"));
    }
    for digest in digests {
        let (status, _, _, bytes) = fetch(ctx, by_digest(url, digest)?)?;
        if status != StatusCode::OK || hex(&bytes) != digest {
            return Err(format!(
                "a recorded {name} version is not fetchable by its digest"
            ));
        }
    }
    for unknown in ["0".repeat(64), "A".repeat(64), "abc".to_owned()] {
        let (status, _, _, _) = fetch(ctx, by_digest(url, &unknown)?)?;
        if status != StatusCode::NOT_FOUND {
            return Err(format!("an unknown or malformed {name} digest was not 404"));
        }
    }
    Ok(())
}

/// Every reader, whatever the visibility policy, finds the latest change event and it matches
/// the descriptor.
pub(super) fn history(
    ctx: &CollaborationRun<'_>,
    pointer: &Value,
    document: &Document,
) -> Result<(), String> {
    let kind = document.event_kind;
    let readers = [Some(ctx.writer), Some(ctx.reader), ctx.peer];
    for party in readers.into_iter().flatten() {
        let events = read_history(ctx, party.token)?;
        let latest = events
            .iter()
            .filter(|event| event["kind"] == kind)
            .max_by_key(|event| event["sequence"].as_u64().unwrap_or(0))
            .ok_or_else(|| format!("{} cannot see a {kind} event", party.principal))?;
        let record = &latest["body"][document.name];
        if latest["actor"] != Value::Null
            || record["sha256"] != pointer["sha256"]
            || record["version"] != pointer["version"]
            || record["previous_sha256"] != pointer["previous_sha256"]
            || latest["timestamp"] != pointer["changed_at"]
        {
            return Err(format!(
                "the latest {kind} event does not match the descriptor"
            ));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
