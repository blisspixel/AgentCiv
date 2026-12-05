//! Locate one room's descriptor from a name the operator gave, with one RFC 7033 WebFinger
//! query (`docs/PEER_LIST.md` section 17).
//!
//! The name is a room origin or a world id. The query goes only where the operator pointed:
//! the origin itself, or for a world id the WebFinger origin the operator named, under the
//! same rules as the peer list client (literal loopback, or public HTTPS only when the
//! operator's `public_https` policy permits that origin, resolved once, checked addresses,
//! verified TLS, no redirect). The answer is untrusted: the reader reports the room origin it
//! names and contacts nothing else. It does not fetch the located descriptor, move a pin, or
//! add a seed; an operator who wants the room adds its origin to a peer configuration, and the
//! room is then verified exactly as any seed is.

use crate::peers::fetch::{HttpFetcher, SystemResolver, address};
use crate::peers::{
    FetchError, PeerBudgets, PublicHttps, is_world_id, loopback_origin, sha256_hex,
};
use crate::webfinger::{MAX_WEBFINGER_BYTES, inspect_webfinger_json};
use crate::{Error, Result};
use serde::Deserialize;
use serde_json::{Value, json};

use std::sync::Arc;

pub const FORMAT: &str = "agentciv-room-location/0.1-example";
pub const MAX_LOCATE_CONFIG_BYTES: usize = 16_384;
const DISCOVERY_PATH: &str = "/.well-known/agentciv";

/// Trusted operator input. Nothing in it is read from a fetched document.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LocateConfig {
    /// A room origin, or a world id (`civ:...`) with `webfinger_origin`.
    pub resource: String,
    /// Where to ask about a world id. For an origin it may be omitted or must equal it.
    #[serde(default)]
    pub webfinger_origin: Option<String>,
    /// Off unless the operator turns it on, as for `fetch-peers`.
    #[serde(default)]
    pub public_https: PublicHttps,
    /// Only `seconds` and `request_seconds` matter here.
    #[serde(default)]
    pub budgets: PeerBudgets,
}

/// One WebFinger query. The HTTP adapter is one implementation; tests use their own.
pub trait WebFingerFetcher {
    fn webfinger(
        &mut self,
        origin: &str,
        resource: &str,
        allowance: usize,
    ) -> std::result::Result<Vec<u8>, FetchError>;
}

impl WebFingerFetcher for HttpFetcher {
    fn webfinger(
        &mut self,
        origin: &str,
        resource: &str,
        allowance: usize,
    ) -> std::result::Result<Vec<u8>, FetchError> {
        self.fetch_webfinger(origin, resource, allowance)
    }
}

/// A room origin the reader can read: canonical literal loopback or a public HTTPS origin.
fn room_origin(text: &str) -> bool {
    loopback_origin(text) || address::public_origin(text).is_some()
}

impl LocateConfig {
    pub fn parse(input: &str) -> Result<Self> {
        if input.len() > MAX_LOCATE_CONFIG_BYTES {
            return Err(Error::InputLimit);
        }
        let value = agentciv_archive::parse_unique(input).map_err(|_| Error::InvalidJson)?;
        let config: Self = serde_json::from_value(value).map_err(|_| Error::Configuration)?;
        config.query_origin()?;
        Ok(config)
    }

    /// The origin the query goes to, after every operator rule is checked.
    fn query_origin(&self) -> Result<&str> {
        let origin = if is_world_id(&self.resource) {
            self.webfinger_origin
                .as_deref()
                .ok_or(Error::Configuration)?
        } else if room_origin(&self.resource) {
            if self
                .webfinger_origin
                .as_deref()
                .is_some_and(|named| named != self.resource)
            {
                return Err(Error::Configuration);
            }
            &self.resource
        } else {
            return Err(Error::Configuration);
        };
        let reachable = loopback_origin(origin) || self.public_https.permits(origin);
        if !reachable || self.budgets.validate().is_err() {
            return Err(Error::Configuration);
        }
        Ok(origin)
    }
}

fn not_located(config: &LocateConfig, origin: &str, code: &str) -> Value {
    json!({
        "format": FORMAT,
        "outcome": "not_located",
        "code": code,
        "resource": config.resource,
        "webfinger_origin": origin,
        "room_contacted": false
    })
}

/// Ask once and judge the answer. Never contacts the located room.
pub fn locate_with(config: &LocateConfig, fetcher: &mut impl WebFingerFetcher) -> Result<Value> {
    let origin = config.query_origin()?;
    let bytes = match fetcher.webfinger(origin, &config.resource, MAX_WEBFINGER_BYTES) {
        Ok(bytes) => bytes,
        Err(error) => return Ok(not_located(config, origin, error.code())),
    };
    let Ok(text) = String::from_utf8(bytes) else {
        return Ok(not_located(config, origin, "invalid_utf8"));
    };
    let Ok(report) = inspect_webfinger_json(&text) else {
        return Ok(not_located(config, origin, "invalid_jrd"));
    };
    let rooms: Vec<&str> = report["room_links"]
        .as_array()
        .map(|links| links.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    let href = match rooms.as_slice() {
        [] => return Ok(not_located(config, origin, "no_room_link")),
        [href] => *href,
        _ => return Ok(not_located(config, origin, "ambiguous_room_link")),
    };
    let Some(located) = href
        .strip_suffix(DISCOVERY_PATH)
        .filter(|located| room_origin(located))
    else {
        return Ok(not_located(config, origin, "nonstandard_room_link"));
    };
    // A public answer never points the reader at a room on this machine.
    if !loopback_origin(origin) && loopback_origin(located) {
        return Ok(not_located(config, origin, "loopback_from_public"));
    }
    let named = report["subject"] == config.resource.as_str()
        || serde_json::from_str::<Value>(&text)
            .ok()
            .and_then(|document| document["aliases"].as_array().cloned())
            .is_some_and(|aliases| {
                aliases
                    .iter()
                    .any(|alias| alias == config.resource.as_str())
            });
    Ok(json!({
        "format": FORMAT,
        "outcome": "located",
        "resource": config.resource,
        "webfinger_origin": origin,
        "jrd_sha256": sha256_hex(text.as_bytes()),
        "subject": report["subject"],
        "resource_named": named,
        "room_origin": located,
        "discovery_url": href,
        "same_origin": located == origin,
        "room_contacted": false,
        "content_trust": "untrusted_webfinger_jrd",
        "trust_changed": false
    }))
}

/// [`locate_with`] over the network with the system resolver.
pub fn locate(config: &LocateConfig) -> Result<Value> {
    let mut fetcher = HttpFetcher::with_public(
        &config.budgets,
        &config.public_https,
        Arc::new(SystemResolver),
    )?;
    locate_with(config, &mut fetcher)
}

#[cfg(test)]
mod tests;
