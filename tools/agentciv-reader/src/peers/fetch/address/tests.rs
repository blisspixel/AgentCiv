//! The address classification table: every refused range at its edges, IPv6 forms that carry
//! an IPv4 address, and the public addresses on either side of a refused range.

use super::*;

fn check(text: &str) -> Option<&'static str> {
    refused(text.parse().unwrap())
}

#[test]
fn every_refused_ipv4_range_is_refused_at_both_edges() {
    for (first, last, reason) in [
        ("0.0.0.0", "0.255.255.255", "this_network"),
        ("10.0.0.0", "10.255.255.255", "private"),
        ("100.64.0.0", "100.127.255.255", "shared_cgnat"),
        ("127.0.0.0", "127.255.255.255", "loopback"),
        ("169.254.0.0", "169.254.255.255", "link_local"),
        ("172.16.0.0", "172.31.255.255", "private"),
        ("192.0.0.0", "192.0.0.255", "protocol_assignment"),
        ("192.0.2.0", "192.0.2.255", "documentation"),
        ("192.31.196.0", "192.31.196.255", "protocol_assignment"),
        ("192.52.193.0", "192.52.193.255", "protocol_assignment"),
        ("192.88.99.0", "192.88.99.255", "relay_anycast"),
        ("192.168.0.0", "192.168.255.255", "private"),
        ("192.175.48.0", "192.175.48.255", "protocol_assignment"),
        ("198.18.0.0", "198.19.255.255", "benchmarking"),
        ("198.51.100.0", "198.51.100.255", "documentation"),
        ("203.0.113.0", "203.0.113.255", "documentation"),
        ("224.0.0.0", "239.255.255.255", "multicast"),
        ("240.0.0.0", "255.255.255.255", "reserved"),
    ] {
        assert_eq!(check(first), Some(reason), "{first}");
        assert_eq!(check(last), Some(reason), "{last}");
    }
}

#[test]
fn cloud_metadata_addresses_are_refused() {
    for (address, reason) in [
        ("169.254.169.254", "link_local"),
        ("169.254.170.2", "link_local"),
        ("100.100.100.200", "shared_cgnat"),
        ("168.63.129.16", "cloud_metadata"),
        ("192.0.0.192", "protocol_assignment"),
        ("fd00:ec2::254", "unique_local"),
        ("::ffff:169.254.169.254", "link_local"),
        ("::ffff:168.63.129.16", "cloud_metadata"),
    ] {
        assert_eq!(check(address), Some(reason), "{address}");
    }
}

#[test]
fn public_ipv4_addresses_next_to_refused_ranges_are_accepted() {
    for address in [
        "1.1.1.1",
        "8.8.8.8",
        "9.255.255.255",
        "11.0.0.0",
        "100.63.255.255",
        "100.128.0.0",
        "126.255.255.255",
        "128.0.0.0",
        "168.63.129.15",
        "168.63.129.17",
        "169.253.255.255",
        "169.255.0.0",
        "172.15.255.255",
        "172.32.0.0",
        "192.0.1.0",
        "192.0.3.0",
        "192.167.255.255",
        "192.169.0.0",
        "198.17.255.255",
        "198.20.0.0",
        "223.255.255.255",
    ] {
        assert_eq!(check(address), None, "{address}");
    }
}

#[test]
fn ipv6_special_ranges_are_refused() {
    for (address, reason) in [
        ("::", "unspecified"),
        ("::1", "loopback"),
        ("::2", "ipv4_compatible_or_reserved"),
        ("::127.0.0.1", "ipv4_compatible_or_reserved"),
        ("::8.8.8.8", "ipv4_compatible_or_reserved"),
        ("64:ff9b::a00:1", "ipv4_translation"),
        ("64:ff9b::808:808", "ipv4_translation"),
        ("64:ff9b:1::1", "ipv4_translation"),
        ("100::1", "not_global_unicast"),
        ("5f00::1", "not_global_unicast"),
        ("4000::1", "not_global_unicast"),
        ("1fff:ffff::1", "not_global_unicast"),
        ("2001::1", "protocol_assignment"),
        (
            "2001:0:4136:e378:8000:63bf:3fff:fdd2",
            "protocol_assignment",
        ),
        ("2001:1ff::1", "protocol_assignment"),
        ("2001:db8::1", "documentation"),
        ("2001:db8:ffff:ffff:ffff:ffff:ffff:ffff", "documentation"),
        ("2002:a00:1::1", "ipv4_tunnel"),
        ("2002:808:808::1", "ipv4_tunnel"),
        ("3fff::1", "documentation"),
        ("3fff:fff::1", "documentation"),
        ("fc00::1", "unique_local"),
        ("fdff:ffff::1", "unique_local"),
        ("fe80::1", "link_local"),
        ("febf::1", "link_local"),
        ("fec0::1", "site_local"),
        ("ff02::1", "multicast"),
        ("ff0e::1", "multicast"),
    ] {
        assert_eq!(check(address), Some(reason), "{address}");
    }
}

#[test]
fn ipv4_mapped_addresses_are_judged_as_the_address_they_carry() {
    for (address, expected) in [
        ("::ffff:127.0.0.1", Some("loopback")),
        ("::ffff:10.1.2.3", Some("private")),
        ("::ffff:172.16.0.1", Some("private")),
        ("::ffff:192.168.1.1", Some("private")),
        ("::ffff:100.64.0.1", Some("shared_cgnat")),
        ("::ffff:0.0.0.0", Some("this_network")),
        ("::ffff:224.0.0.1", Some("multicast")),
        ("::ffff:255.255.255.255", Some("reserved")),
        ("::ffff:192.0.2.1", Some("documentation")),
        // A public IPv4 address in mapped form is still refused: a public room publishes it
        // as an A record, and the mapped spelling is a common way around filters.
        ("::ffff:8.8.8.8", Some("ipv4_mapped")),
    ] {
        assert_eq!(check(address), expected, "{address}");
    }
}

#[test]
fn public_ipv6_addresses_are_accepted() {
    for address in [
        "2000::1",
        "2001:200::1",
        "2001:4860:4860::8888",
        "2001:db7:ffff::1",
        "2001:db9::1",
        "2003::1",
        "2606:4700:4700::1111",
        "3ffe:ffff::1",
        "3fff:1000::1",
    ] {
        assert_eq!(check(address), None, "{address}");
    }
}

#[test]
fn only_canonical_public_https_origins_are_eligible() {
    assert_eq!(
        public_origin("https://room.example"),
        Some(("room.example", 443))
    );
    assert_eq!(
        public_origin("https://a-1.room.example:8443"),
        Some(("a-1.room.example", 8443))
    );
    // A hexadecimal-looking label that is not all hexadecimal, or not last, is a name.
    for origin in [
        "https://room.0xg",
        "https://0x7f.example",
        "https://room.x0a",
    ] {
        assert!(public_origin(origin).is_some(), "{origin}");
    }
    for origin in [
        "http://room.example",
        "https://room.example:443",
        "https://room.example:0",
        "https://room.example:08443",
        "https://room.example:65536",
        "https://room.example:",
        "https://room.example/",
        "https://room.example/path",
        "https://user@room.example",
        "https://Room.example",
        "https://room",
        "https://room.example.",
        "https://.room.example",
        "https://-room.example",
        "https://room-.example",
        "https://room_1.example",
        "https://127.0.0.1",
        "https://10.0.0.1:8443",
        "https://[::1]",
        "https://[2001:4860:4860::8888]",
        "https://0x7f.1",
        // A last label in hexadecimal is read as an IPv4 address by a URL parser.
        "https://127.0.0.0x1",
        "https://0x7f.0x1",
        "https://10.0.0.0xa",
        "https://room.0x",
        "https://localhost",
        "https://room.localhost",
        "https://printer.local",
        "https://metadata.google.internal",
        "https://room.home.arpa",
        "https://1.0.0.127.in-addr.arpa",
        "https://room.onion",
        "https://room.invalid",
        "https://room.alt",
    ] {
        assert_eq!(public_origin(origin), None, "{origin}");
    }
    let long = format!("https://{}.example", "a".repeat(64));
    assert_eq!(public_origin(&long), None);
    let many = format!("https://{}example", "abcdefghi.".repeat(25));
    assert_eq!(public_origin(&many), None);
}
