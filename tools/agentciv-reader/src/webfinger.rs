//! Offline structural and URI hygiene inspection for RFC 7033 WebFinger JRD documents.
//! Validates schema, rejects duplicate JSON keys and control characters, enforces strict
//! URI hygiene on AgentCiv discovery links, and summarizes discovered room and peers links.
//! Does not perform network requests, prove room liveliness, or grant authorization.

use crate::{Error, Result};
use agentciv_archive::parse_unique;
use serde_json::{Value, json};
use std::fs::File;
use std::io::Read;
use std::net::{Ipv4Addr, Ipv6Addr};
use std::path::Path;
use std::sync::OnceLock;

/// Local byte ceiling for a single WebFinger JRD document (64 KiB).
pub const MAX_WEBFINGER_BYTES: usize = 65_536;

/// AgentCiv WebFinger link relation for a room world descriptor (`/.well-known/agentciv`).
pub const REL_ROOM: &str = "https://agentciv.io/rel/room";

/// AgentCiv WebFinger link relation for a signed peer referral list (`/.well-known/agentciv-peers.json`).
pub const REL_PEERS: &str = "https://agentciv.io/rel/peers";

const SCHEMA: &str = include_str!("../../../schemas/webfinger-jrd.schema.json");

fn validator() -> &'static jsonschema::Validator {
    static VALIDATOR: OnceLock<jsonschema::Validator> = OnceLock::new();
    VALIDATOR.get_or_init(|| {
        let schema: Value = serde_json::from_str(SCHEMA).expect("bundled webfinger schema parses");
        jsonschema::options()
            .offline()
            .should_validate_formats(true)
            .build(&schema)
            .expect("bundled webfinger schema compiles offline")
    })
}

fn contains_control_chars(value: &Value) -> bool {
    match value {
        Value::String(s) => s.chars().any(char::is_control),
        Value::Array(items) => items.iter().any(contains_control_chars),
        Value::Object(map) => map
            .iter()
            .any(|(k, v)| k.chars().any(char::is_control) || contains_control_chars(v)),
        _ => false,
    }
}

fn parse_port(raw: &str) -> Option<u16> {
    if raw.is_empty() || raw.starts_with('0') {
        return None;
    }
    raw.parse::<u16>().ok().filter(|&port| port > 0)
}

fn is_allowed_ipv4(ip: Ipv4Addr) -> bool {
    if ip == Ipv4Addr::LOCALHOST {
        return true;
    }
    let [a, b, _, _] = ip.octets();
    let is_cgnat = a == 100 && (b & 0xc0) == 64;
    let is_reserved = a >= 240;
    !(ip.is_loopback()
        || ip.is_private()
        || ip.is_link_local()
        || ip.is_unspecified()
        || ip.is_multicast()
        || ip.is_broadcast()
        || is_cgnat
        || is_reserved)
}

fn is_allowed_ipv6(ip: Ipv6Addr) -> bool {
    if ip == Ipv6Addr::LOCALHOST {
        return true;
    }
    !(ip.is_unspecified()
        || ip.is_multicast()
        || ip.is_unicast_link_local()
        || ip.is_unique_local()
        || ip.to_ipv4_mapped().is_some())
}

fn extract_host_from_authority(authority: &str) -> Option<&str> {
    if authority.is_empty() || authority.contains('@') {
        return None;
    }
    if let Some(rest) = authority.strip_prefix('[') {
        let (addr, tail) = rest.split_once(']')?;
        if !tail.is_empty() {
            let port = tail.strip_prefix(':')?;
            parse_port(port)?;
        }
        return Some(addr);
    }
    if let Some((host, port)) = authority.rsplit_once(':') {
        parse_port(port)?;
        if host.is_empty() || host.contains(':') {
            return None;
        }
        return Some(host);
    }
    Some(authority)
}

/// Validate an AgentCiv discovery target URL (`rel/room` or `rel/peers`).
/// Allows `https://` to public hosts or literal loopback, or `http://127.0.0.1` / `http://[::1]`
/// for local testing. Rejects `http://localhost`, non-loopback `http://`, embedded credentials,
/// private/link-local/unspecified IP literals, queries/fragments, and control characters.
fn validate_agentciv_url(uri: &str) -> bool {
    if uri.is_empty()
        || uri.len() > 2048
        || uri.chars().any(|c| c.is_control() || c.is_whitespace())
        || uri.contains('?')
        || uri.contains('#')
    {
        return false;
    }
    let (is_https, rest) = if let Some(rest) = uri.strip_prefix("https://") {
        (true, rest)
    } else if let Some(rest) = uri.strip_prefix("http://") {
        (false, rest)
    } else {
        return false;
    };
    let authority = rest.split('/').next().unwrap_or("");
    let Some(host) = extract_host_from_authority(authority) else {
        return false;
    };
    if !is_https {
        return host == "127.0.0.1" || host == "::1";
    }
    let lower = host.to_ascii_lowercase();
    if lower == "localhost" || lower.ends_with(".localhost") {
        return false;
    }
    if let Ok(ip) = host.parse::<Ipv4Addr>() {
        return is_allowed_ipv4(ip);
    }
    if let Ok(ip) = host.parse::<Ipv6Addr>() {
        return is_allowed_ipv6(ip);
    }
    true
}

/// Validate a non-AgentCiv JRD URI (`aliases` or other link `href`s).
/// Rejects control characters, whitespace, dangerous schemes (`file:`, `javascript:`, `data:`,
/// `vbscript:`, `blob:`), and embedded authority credentials (`user:pass@`).
fn validate_general_uri(uri: &str) -> bool {
    if uri.is_empty() || uri.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return false;
    }
    let Some((scheme, rest)) = uri.split_once(':') else {
        return false;
    };
    let lower_scheme = scheme.to_ascii_lowercase();
    if matches!(
        lower_scheme.as_str(),
        "file" | "javascript" | "data" | "vbscript" | "blob"
    ) {
        return false;
    }
    if let Some(after_slashes) = rest.strip_prefix("//") {
        let authority = after_slashes.split(['/', '?', '#']).next().unwrap_or("");
        if authority.contains('@') {
            return false;
        }
    }
    true
}

/// Inspect one bounded RFC 7033 WebFinger JRD JSON document offline.
/// Validates schema, rejects duplicate JSON keys and control characters, enforces strict
/// URI hygiene, and summarizes discovered AgentCiv room and peers links.
/// Does not perform network access, verify room liveliness, or transfer authority.
pub fn inspect_webfinger_json(raw: &str) -> Result<Value> {
    if raw.len() > MAX_WEBFINGER_BYTES {
        return Err(Error::InputLimit);
    }
    let value = parse_unique(raw).map_err(|_| Error::InvalidJson)?;
    if !validator().is_valid(&value) || contains_control_chars(&value) {
        return Err(Error::InvalidWebFinger);
    }

    let subject = value["subject"].as_str().ok_or(Error::InvalidWebFinger)?;
    if subject.starts_with("https://") && !validate_agentciv_url(subject) {
        return Err(Error::InvalidWebFinger);
    }

    if let Some(aliases) = value.get("aliases").and_then(Value::as_array) {
        for alias in aliases {
            let alias_str = alias.as_str().ok_or(Error::InvalidWebFinger)?;
            if !validate_general_uri(alias_str) {
                return Err(Error::InvalidWebFinger);
            }
        }
    }

    let links = value["links"].as_array().ok_or(Error::InvalidWebFinger)?;
    let mut room_links = Vec::new();
    let mut peers_links = Vec::new();
    let mut other_link_count: usize = 0;

    for link in links {
        let rel = link["rel"].as_str().ok_or(Error::InvalidWebFinger)?;
        let href = link.get("href").and_then(Value::as_str);
        match rel {
            REL_ROOM => {
                let target = href.ok_or(Error::InvalidWebFinger)?;
                if !validate_agentciv_url(target) {
                    return Err(Error::InvalidWebFinger);
                }
                room_links.push(target.to_owned());
            }
            REL_PEERS => {
                let target = href.ok_or(Error::InvalidWebFinger)?;
                if !validate_agentciv_url(target) {
                    return Err(Error::InvalidWebFinger);
                }
                peers_links.push(target.to_owned());
            }
            _ => {
                if let Some(target) = href
                    && !validate_general_uri(target)
                {
                    return Err(Error::InvalidWebFinger);
                }
                other_link_count += 1;
            }
        }
    }

    Ok(json!({
        "outcome": "valid",
        "content_trust": "untrusted_webfinger_jrd",
        "outside_systems": "not_granted",
        "verification_scope": "offline_jrd_structure_and_uri_hygiene_only",
        "room_liveliness_verified": false,
        "authority_transferred": false,
        "subject": subject,
        "room_links": room_links,
        "peers_links": peers_links,
        "other_link_count": other_link_count,
    }))
}

/// Read a bounded file from disk and inspect it as an RFC 7033 WebFinger JRD document offline.
pub fn inspect_webfinger_file(path: &Path) -> Result<Value> {
    let mut bytes = Vec::new();
    File::open(path)
        .map_err(|_| Error::InputUnavailable)?
        .take((MAX_WEBFINGER_BYTES + 1) as u64)
        .read_to_end(&mut bytes)
        .map_err(|_| Error::InputUnavailable)?;
    if bytes.len() > MAX_WEBFINGER_BYTES {
        return Err(Error::InputLimit);
    }
    let raw = String::from_utf8(bytes).map_err(|_| Error::InvalidUtf8)?;
    inspect_webfinger_json(&raw)
}
