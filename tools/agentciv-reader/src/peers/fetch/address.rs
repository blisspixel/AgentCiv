//! Which resolved addresses the public HTTPS mode may connect to, and which origin names it
//! may resolve at all.
//!
//! An address is refused when it is not globally reachable unicast: loopback, private
//! (RFC 1918), shared CGNAT space, link-local, unique local, multicast, unspecified, broadcast,
//! reserved, documentation, benchmarking, protocol assignment, and translation or tunnel forms
//! that carry an IPv4 address inside an IPv6 one, plus known cloud metadata addresses that sit
//! in otherwise public space. IPv6 outside `2000::/3` is refused as a whole, so a range assigned
//! later is refused until this table says otherwise.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

/// IPv4 ranges that are never contacted, with the reason reported by [`refused`].
const V4: [([u8; 4], u8, &str); 18] = [
    ([0, 0, 0, 0], 8, "this_network"),
    ([10, 0, 0, 0], 8, "private"),
    ([100, 64, 0, 0], 10, "shared_cgnat"),
    ([127, 0, 0, 0], 8, "loopback"),
    // 169.254.169.254 is the metadata service of several clouds.
    ([169, 254, 0, 0], 16, "link_local"),
    ([172, 16, 0, 0], 12, "private"),
    ([192, 0, 0, 0], 24, "protocol_assignment"),
    ([192, 0, 2, 0], 24, "documentation"),
    ([192, 31, 196, 0], 24, "protocol_assignment"),
    ([192, 52, 193, 0], 24, "protocol_assignment"),
    ([192, 88, 99, 0], 24, "relay_anycast"),
    ([192, 168, 0, 0], 16, "private"),
    ([192, 175, 48, 0], 24, "protocol_assignment"),
    ([198, 18, 0, 0], 15, "benchmarking"),
    ([198, 51, 100, 0], 24, "documentation"),
    ([203, 0, 113, 0], 24, "documentation"),
    ([224, 0, 0, 0], 4, "multicast"),
    // 240.0.0.0/4 is reserved and includes the limited broadcast address.
    ([240, 0, 0, 0], 4, "reserved"),
];

/// Cloud metadata and platform addresses in otherwise public space. 168.63.129.16 is the
/// Azure platform endpoint. The Alibaba (100.100.100.200) and the common 169.254.169.254
/// metadata addresses are already inside refused ranges.
const V4_METADATA: [[u8; 4]; 1] = [[168, 63, 129, 16]];

/// IPv6 ranges inside `2000::/3` that are still refused.
const V6: [([u16; 8], u8, &str); 4] = [
    // Teredo, ORCHID, benchmarking and other IETF protocol assignments.
    ([0x2001, 0, 0, 0, 0, 0, 0, 0], 23, "protocol_assignment"),
    ([0x2001, 0x0db8, 0, 0, 0, 0, 0, 0], 32, "documentation"),
    // 6to4 carries an IPv4 address, which may be a private one.
    ([0x2002, 0, 0, 0, 0, 0, 0, 0], 16, "ipv4_tunnel"),
    ([0x3fff, 0, 0, 0, 0, 0, 0, 0], 20, "documentation"),
];

fn v4_in(address: Ipv4Addr, network: [u8; 4], prefix: u8) -> bool {
    let mask = u32::MAX.checked_shl(32 - u32::from(prefix)).unwrap_or(0);
    u32::from(address) & mask == u32::from(Ipv4Addr::from(network)) & mask
}

fn v6_in(address: Ipv6Addr, network: [u16; 8], prefix: u8) -> bool {
    let mask = u128::MAX.checked_shl(128 - u32::from(prefix)).unwrap_or(0);
    u128::from(address) & mask == u128::from(Ipv6Addr::from(network)) & mask
}

fn refused_v4(address: Ipv4Addr) -> Option<&'static str> {
    if V4_METADATA.contains(&address.octets()) {
        return Some("cloud_metadata");
    }
    V4.iter()
        .find(|(network, prefix, _)| v4_in(address, *network, *prefix))
        .map(|(_, _, reason)| *reason)
}

fn refused_v6(address: Ipv6Addr) -> Option<&'static str> {
    if address.is_unspecified() {
        return Some("unspecified");
    }
    if address.is_loopback() {
        return Some("loopback");
    }
    let segments = address.segments();
    // ::ffff:0:0/96, IPv4-mapped: judged as the IPv4 address it carries.
    if let Some(inner) = address.to_ipv4_mapped() {
        return Some(refused_v4(inner).unwrap_or("ipv4_mapped"));
    }
    // 64:ff9b::/96 (NAT64) and 64:ff9b:1::/48 (local NAT64) reach IPv4 through a translator
    // on the reader's own network.
    if v6_in(address, [0x64, 0xff9b, 0, 0, 0, 0, 0, 0], 96)
        || v6_in(address, [0x64, 0xff9b, 1, 0, 0, 0, 0, 0], 48)
    {
        return Some("ipv4_translation");
    }
    // ::/96, the deprecated IPv4-compatible form, and the rest of ::/8.
    if segments[0] & 0xff00 == 0 {
        return Some("ipv4_compatible_or_reserved");
    }
    if segments[0] & 0xfe00 == 0xfc00 {
        return Some("unique_local");
    }
    if segments[0] & 0xffc0 == 0xfe80 {
        return Some("link_local");
    }
    if segments[0] & 0xffc0 == 0xfec0 {
        return Some("site_local");
    }
    if segments[0] & 0xff00 == 0xff00 {
        return Some("multicast");
    }
    // The AWS IPv6 metadata address, fd00:ec2::254, is unique local and refused above.
    if segments[0] & 0xe000 != 0x2000 {
        // 100::/64 discard, 5f00::/16 SRv6, and every range not yet assigned for global
        // unicast.
        return Some("not_global_unicast");
    }
    V6.iter()
        .find(|(network, prefix, _)| v6_in(address, *network, *prefix))
        .map(|(_, _, reason)| *reason)
}

/// Why the public HTTPS mode refuses to connect to `address`, or `None` when it may.
pub fn refused(address: IpAddr) -> Option<&'static str> {
    match address {
        IpAddr::V4(address) => refused_v4(address),
        IpAddr::V6(address) => refused_v6(address),
    }
}

/// Top-level names reserved for local or special use (RFC 6761, 6762, 7686, 8375, 9476, and
/// ICANN's `.internal`). A name under one is never resolved: the answer would come from the
/// reader's own network, or the lookup itself would leak there.
const SPECIAL_USE: [&str; 7] = [
    "alt",
    "arpa",
    "internal",
    "invalid",
    "local",
    "localhost",
    "onion",
];

/// Whether a URL parser (WHATWG URL, which `reqwest` uses) reads a host with this last label
/// as an IPv4 address: the label is decimal digits, or `0x` followed by hexadecimal digits or
/// nothing. Such a host would be dialed as an address literal, never through the checked
/// resolution, so it is not a name.
fn ends_in_a_number(label: &str) -> bool {
    label.bytes().all(|byte| byte.is_ascii_digit())
        || label
            .strip_prefix("0x")
            .is_some_and(|hex| hex.bytes().all(|byte| byte.is_ascii_hexdigit()))
}

/// The host and port of a canonical public HTTPS origin, `https://name[:port]`, as section 3
/// of `docs/PEER_LIST.md` writes it: a lowercase DNS name of at least two labels whose last
/// label is not numeric (decimal, or `0x` hexadecimal), no default port, and nothing after
/// the authority. An IP literal, a special-use name, and any other spelling give `None`.
pub fn public_origin(origin: &str) -> Option<(&str, u16)> {
    let authority = origin.strip_prefix("https://")?;
    let (host, port) = match authority.split_once(':') {
        Some((host, port)) => {
            let number: u16 = port.parse().ok()?;
            if number == 0 || number == 443 || number.to_string() != port {
                return None;
            }
            (host, number)
        }
        None => (authority, 443),
    };
    let labels: Vec<&str> = host.split('.').collect();
    let label_ok = |label: &&str| {
        (1..=63).contains(&label.len())
            && label
                .bytes()
                .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
            && !label.starts_with('-')
            && !label.ends_with('-')
    };
    let last = labels.last()?;
    if host.len() > 253
        || labels.len() < 2
        || !labels.iter().all(label_ok)
        || ends_in_a_number(last)
        || SPECIAL_USE.contains(last)
    {
        return None;
    }
    Some((host, port))
}

#[cfg(test)]
mod tests;
