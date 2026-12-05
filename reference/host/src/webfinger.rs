//! Optional `discovery.webfinger` (`docs/PEER_LIST.md` section 17): an RFC 7033 WebFinger
//! answer naming where this world's descriptor and discovery documents live.
//!
//! The host answers for exactly two resources, its advertised origin and its world id, and
//! nothing else. It never maps a principal, a credential, or any other name, so a query
//! cannot enumerate who is in the room. The answer is a locator, not a trust statement: a
//! reader still fetches the descriptor and verifies any signed document as it would without
//! WebFinger.

use serde_json::{Value, json};

/// The WebFinger path (RFC 7033 section 10.1).
pub const WEBFINGER_PATH: &str = "/.well-known/webfinger";
/// Link relation for the world descriptor.
pub const REL_ROOM: &str = "https://agentciv.io/rel/room";
/// Link relation for the signed peer list.
pub const REL_PEERS: &str = "https://agentciv.io/rel/peers";
/// Link relation for the signed room key rotation statements.
pub const REL_ROOM_KEYS: &str = "https://agentciv.io/rel/room-keys";
/// Longest query string read, in bytes.
pub const MAX_QUERY_BYTES: usize = 2048;
/// Longest decoded `resource` value, in bytes.
pub const MAX_RESOURCE_BYTES: usize = 512;
/// Most `rel` parameters in one query.
pub const MAX_RELS: usize = 8;
/// Longest cache lifetime of an answer, in seconds.
pub const MAX_CACHE_SECONDS: i64 = 300;
const CONTENT_TRUST: &str = "https://agentciv.io/ns/content-trust";

/// A well-formed query: one `resource` and any requested link relations.
#[derive(Debug, PartialEq, Eq)]
pub struct Query {
    pub resource: String,
    pub rels: Vec<String>,
}

fn hex_value(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

/// RFC 3986 percent-decoding into UTF-8. `+` stays `+`. A truncated or non-hex escape, or a
/// result that is not UTF-8, is malformed.
pub fn percent_decode(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' {
            let high = hex_value(*bytes.get(index + 1)?)?;
            let low = hex_value(*bytes.get(index + 2)?)?;
            decoded.push(high << 4 | low);
            index += 3;
        } else {
            decoded.push(bytes[index]);
            index += 1;
        }
    }
    String::from_utf8(decoded).ok()
}

/// Parse a raw query string. `None` is a bad request: no query, an oversized one, a malformed
/// escape, no `resource`, more than one `resource`, an empty or oversized `resource`, or too
/// many or oversized `rel` values. Other parameters are ignored, as RFC 7033 allows.
pub fn parse_query(raw: Option<&str>) -> Option<Query> {
    let raw = raw?;
    if raw.len() > MAX_QUERY_BYTES {
        return None;
    }
    let mut resource = None;
    let mut rels = Vec::new();
    for pair in raw.split('&').filter(|pair| !pair.is_empty()) {
        let (name, value) = pair.split_once('=').unwrap_or((pair, ""));
        let name = percent_decode(name)?;
        let value = percent_decode(value)?;
        match name.as_str() {
            "resource" => {
                if resource.is_some() || value.is_empty() || value.len() > MAX_RESOURCE_BYTES {
                    return None;
                }
                resource = Some(value);
            }
            "rel" => {
                if value.is_empty() || value.len() > 256 || rels.len() == MAX_RELS {
                    return None;
                }
                rels.push(value);
            }
            _ => {}
        }
    }
    Some(Query {
        resource: resource?,
        rels,
    })
}

/// Whether `resource` names this world: its advertised origin, with or without one trailing
/// `/`, or its world id. The comparison is exact, so no other spelling is a match.
pub fn names_world(resource: &str, origin: &str, world_id: &str) -> bool {
    resource == world_id || resource.strip_suffix('/').unwrap_or(resource) == origin
}

/// The links this world offers, in a fixed order.
pub struct Offered {
    pub peers: bool,
    pub room_keys: bool,
}

/// The JRD for this world. When `rels` is not empty, only links with a requested relation
/// are kept, and `links` may be empty.
pub fn document(origin: &str, world_id: &str, offered: &Offered, rels: &[String]) -> Value {
    let mut links = vec![json!({
        "rel": REL_ROOM,
        "type": "application/json",
        "href": format!("{origin}/.well-known/agentciv")
    })];
    if offered.peers {
        links.push(json!({
            "rel": REL_PEERS,
            "type": "application/json",
            "href": format!("{origin}{}", crate::peers::PEERS_PATH)
        }));
    }
    if offered.room_keys {
        links.push(json!({
            "rel": REL_ROOM_KEYS,
            "type": "application/json",
            "href": format!("{origin}{}", crate::peers::ROOM_KEYS_PATH)
        }));
    }
    if !rels.is_empty() {
        links.retain(|link| rels.iter().any(|rel| link["rel"] == rel.as_str()));
    }
    json!({
        "subject": origin,
        "aliases": [world_id],
        "properties": {CONTENT_TRUST: "untrusted_webfinger_jrd"},
        "links": links
    })
}

#[cfg(test)]
mod tests;
