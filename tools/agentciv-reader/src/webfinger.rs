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

/// AgentCiv WebFinger link relation for signed room key rotation statements
/// (`/.well-known/agentciv-room-keys.json`).
pub const REL_ROOM_KEYS: &str = "https://agentciv.io/rel/room-keys";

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

/// A port as decimal digits only, with no sign and no leading zero.
fn parse_port(raw: &str) -> Option<u16> {
    if raw.is_empty() || raw.starts_with('0') || !raw.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    raw.parse::<u16>().ok().filter(|&port| port > 0)
}

fn is_allowed_ipv4(ip: Ipv4Addr) -> bool {
    if ip == Ipv4Addr::LOCALHOST {
        return true;
    }
    let [a, b, _, _] = ip.octets();
    let is_this_network = a == 0;
    let is_cgnat = a == 100 && (b & 0xc0) == 64;
    let is_reserved = a >= 240;
    !(is_this_network
        || ip.is_loopback()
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
    let seg = ip.segments();
    let is_nat64_well_known = seg[0] == 0x0064
        && seg[1] == 0xff9b
        && seg[2] == 0
        && seg[3] == 0
        && seg[4] == 0
        && seg[5] == 0;
    let is_nat64_local = seg[0] == 0x0064 && seg[1] == 0xff9b && seg[2] == 0x0001;
    let is_ipv4_compat =
        seg[0] == 0 && seg[1] == 0 && seg[2] == 0 && seg[3] == 0 && seg[4] == 0 && seg[5] == 0;
    let is_ipv4_translated =
        seg[0] == 0 && seg[1] == 0 && seg[2] == 0 && seg[3] == 0 && seg[4] == 0xffff && seg[5] == 0;
    let is_site_local = (seg[0] & 0xffc0) == 0xfec0;
    let is_6to4 = seg[0] == 0x2002;
    let is_documentation = seg[0] == 0x2001 && seg[1] == 0x0db8;
    let is_discard = seg[0] == 0x0100 && seg[1] == 0 && seg[2] == 0 && seg[3] == 0;
    !(ip.is_unspecified()
        || ip.is_multicast()
        || ip.is_unicast_link_local()
        || ip.is_unique_local()
        || ip.to_ipv4_mapped().is_some()
        || is_nat64_well_known
        || is_nat64_local
        || is_ipv4_compat
        || is_ipv4_translated
        || is_site_local
        || is_6to4
        || is_documentation
        || is_discard)
}

enum HostKind<'a> {
    Ipv4(Ipv4Addr),
    Ipv6(Ipv6Addr),
    Domain(&'a str),
}

fn extract_host_from_authority(authority: &str) -> Option<HostKind<'_>> {
    if authority.is_empty() || authority.contains('@') {
        return None;
    }
    if let Some(rest) = authority.strip_prefix('[') {
        let (addr, tail) = rest.split_once(']')?;
        if !tail.is_empty() {
            let port = tail.strip_prefix(':')?;
            parse_port(port)?;
        }
        let ip = addr.parse::<Ipv6Addr>().ok()?;
        return Some(HostKind::Ipv6(ip));
    }
    let host = if let Some((host, port)) = authority.rsplit_once(':') {
        parse_port(port)?;
        if host.is_empty() || host.contains(':') {
            return None;
        }
        host
    } else {
        authority
    };
    if let Ok(ip) = host.parse::<Ipv4Addr>() {
        return Some(HostKind::Ipv4(ip));
    }
    Some(HostKind::Domain(host))
}

/// Whether a URL parser reads this label as an IPv4 number: decimal digits, or `0x` followed
/// by hexadecimal digits or by nothing. A bare `0x` is the number zero, so `10.5.0x` is the
/// address 10.5.0.0.
fn is_numeric_or_hex_label(label: &str) -> bool {
    label.bytes().all(|b| b.is_ascii_digit())
        || label
            .strip_prefix("0x")
            .is_some_and(|hex| hex.bytes().all(|b| b.is_ascii_hexdigit()))
}

/// One DNS label: letters, digits, and hyphens, not starting or ending with a hyphen. A
/// percent sign, a backslash, an underscore, or a character outside ASCII is refused, so no
/// decoding or mapping step can turn the name into an address.
fn is_dns_label(label: &str) -> bool {
    (1..=63).contains(&label.len())
        && label
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        && !label.starts_with('-')
        && !label.ends_with('-')
}

fn is_valid_public_dns_host(host: &str) -> bool {
    let lower = host.to_ascii_lowercase();
    if lower == "localhost" || lower.ends_with(".localhost") || lower.ends_with(".localhost.") {
        return false;
    }
    let trimmed = lower.strip_suffix('.').unwrap_or(&lower);
    let labels: Vec<&str> = trimmed.split('.').collect();
    if trimmed.len() > 253 || labels.len() < 2 || !labels.iter().all(|label| is_dns_label(label)) {
        return false;
    }
    if labels.iter().all(|label| is_numeric_or_hex_label(label)) {
        return false;
    }
    let tld = labels[labels.len() - 1];
    !is_numeric_or_hex_label(tld)
}

/// Validate an AgentCiv discovery target URL (`rel/room` or `rel/peers`).
/// Allows `https://` to public hosts or literal loopback, or `http://127.0.0.1` / `http://[::1]`
/// for local testing. Rejects `http://localhost`, non-loopback `http://`, embedded credentials,
/// private/link-local/unspecified/translation IP literals, non-canonical numeric/hex/octal IPv4
/// forms, malformed bracketed IPv6 literals, queries/fragments, and control characters.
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
        return matches!(
            host,
            HostKind::Ipv4(Ipv4Addr::LOCALHOST) | HostKind::Ipv6(Ipv6Addr::LOCALHOST)
        ) && url_parser_agrees(uri, &host);
    }
    let allowed = match host {
        HostKind::Ipv4(ip) => is_allowed_ipv4(ip),
        HostKind::Ipv6(ip) => is_allowed_ipv6(ip),
        HostKind::Domain(domain) => is_valid_public_dns_host(domain),
    };
    allowed && url_parser_agrees(uri, &host)
}

/// Whether a WHATWG URL parser, the kind an HTTP client uses, reads the same host from `uri`
/// as the checks above did. A URL the parser refuses, or one where it finds another host
/// (an address where a name was read, or a different address), is not accepted.
fn url_parser_agrees(uri: &str, host: &HostKind<'_>) -> bool {
    let Ok(parsed) = reqwest::Url::parse(uri) else {
        return false;
    };
    let literal = |text: String| parsed.domain().is_none() && parsed.host_str() == Some(&text);
    match host {
        HostKind::Ipv4(expected) => literal(expected.to_string()),
        HostKind::Ipv6(expected) => literal(format!("[{expected}]")),
        HostKind::Domain(expected) => {
            parsed.domain() == Some(expected.to_ascii_lowercase().as_str())
        }
    }
}

/// Validate a non-AgentCiv JRD URI (`aliases` or other link `href`s).
/// Rejects control characters, whitespace, dangerous schemes (`file:`, `javascript:`, `data:`,
/// `vbscript:`, `blob:`), special schemes missing `//`, and embedded authority credentials.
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
    if matches!(
        lower_scheme.as_str(),
        "http" | "https" | "ws" | "wss" | "ftp"
    ) && !rest.starts_with("//")
    {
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
    if subject.starts_with("http") && !validate_agentciv_url(subject) {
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
    let mut room_keys_links = Vec::new();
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
            REL_ROOM_KEYS => {
                let target = href.ok_or(Error::InvalidWebFinger)?;
                if !validate_agentciv_url(target) {
                    return Err(Error::InvalidWebFinger);
                }
                room_keys_links.push(target.to_owned());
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
        "room_keys_links": room_keys_links,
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_url_parser_reads_a_bare_hex_prefix_as_zero() {
        // The reason `0x` counts as a number here: this is the address 10.5.0.0.
        let parsed = reqwest::Url::parse("https://10.5.0x/").unwrap();
        assert_eq!(parsed.host_str(), Some("10.5.0.0"));
        assert!(parsed.domain().is_none());
        assert!(is_numeric_or_hex_label("0x"));
        assert!(is_numeric_or_hex_label("0x7f"));
        assert!(is_numeric_or_hex_label("127"));
        assert!(!is_numeric_or_hex_label("0xg"));
        assert!(!is_numeric_or_hex_label("org"));
    }

    #[test]
    fn ports_are_unsigned_decimal_without_leading_zero() {
        assert_eq!(parse_port("443"), Some(443));
        assert_eq!(parse_port("65535"), Some(65535));
        for bad in ["", "0", "0443", "+443", "-1", "65536", "44 3", "4e2"] {
            assert_eq!(parse_port(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn the_url_check_itself_refuses_each_ambiguous_host() {
        // Checked below the schema, so the refusal does not depend on its `uri` format.
        for accepted in [
            "https://commons.example.org/.well-known/agentciv",
            "https://Commons.Example.ORG:8443/.well-known/agentciv",
            "https://commons.example.org./.well-known/agentciv",
            "https://93.184.216.34:443/.well-known/agentciv",
            "https://[2001:4860:4860::8888]/.well-known/agentciv",
            "https://127.0.0.1/.well-known/agentciv",
            "http://127.0.0.1:8080/.well-known/agentciv",
            "http://[::1]:8080/.well-known/agentciv",
        ] {
            assert!(validate_agentciv_url(accepted), "{accepted}");
        }
        for refused in [
            "https://10.5.0x/.well-known/agentciv",
            "https://192.168.0X/.well-known/agentciv",
            "https://10.1.0x./.well-known/agentciv",
            "https://169.254.0x/.well-known/agentciv",
            "https://127.0.0.%32/.well-known/agentciv",
            "https://10.0.0.%31/.well-known/agentciv",
            "https://%31%30.0.0.1/.well-known/agentciv",
            "https://10.0.0.1\\.example.org/.well-known/agentciv",
            "https://\u{ff11}\u{ff10}.0.0.1/.well-known/agentciv",
            "https://10\u{3002}0\u{3002}0\u{3002}1/.well-known/agentciv",
            "https://example.\u{ff4f}rg/.well-known/agentciv",
            "https://commons.example.org:+443/.well-known/agentciv",
            "https://[::1]:+443/.well-known/agentciv",
            "https://commons_example.org/.well-known/agentciv",
            "https://-commons.example.org/.well-known/agentciv",
            "https://commons-.example.org/.well-known/agentciv",
            "https://commons..example.org/.well-known/agentciv",
            "http://127.0.0.1:+80/.well-known/agentciv",
        ] {
            assert!(!validate_agentciv_url(refused), "{refused}");
        }
        let long_label = format!("https://{}.example.org/", "a".repeat(64));
        assert!(!validate_agentciv_url(&long_label));
        let long_name = format!("https://{}example.org/", "a.".repeat(125));
        assert!(!validate_agentciv_url(&long_name));
    }
}
