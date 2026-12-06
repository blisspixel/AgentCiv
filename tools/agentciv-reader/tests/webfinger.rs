use agentciv_reader::Error;
use agentciv_reader::webfinger::{
    MAX_WEBFINGER_BYTES, REL_PEERS, REL_ROOM, inspect_webfinger_file, inspect_webfinger_json,
};
use serde_json::{Value, json};
use std::fs;
use std::path::Path;
use std::process::{Command, Output};
use tempfile::TempDir;

fn invoke(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_agentciv-reader"))
        .args(args)
        .output()
        .unwrap()
}

fn assert_failed(output: &Output, expected_exit: i32, expected_code: &str) {
    assert_eq!(output.status.code(), Some(expected_exit));
    assert!(output.stdout.is_empty());
    let failure: Value = serde_json::from_slice(&output.stderr).unwrap();
    assert_eq!(failure["outcome"], "failed");
    assert_eq!(failure["code"], expected_code);
}

#[test]
fn valid_checked_in_webfinger_fixture_passes_lib_file_and_cli() {
    let raw = include_str!("../../../conformance/fixtures/valid/webfinger-jrd.json");
    let report = inspect_webfinger_json(raw).unwrap();

    assert_eq!(report["outcome"], "valid");
    assert_eq!(report["content_trust"], "untrusted_webfinger_jrd");
    assert_eq!(report["outside_systems"], "not_granted");
    assert_eq!(
        report["verification_scope"],
        "offline_jrd_structure_and_uri_hygiene_only"
    );
    assert_eq!(report["room_liveliness_verified"], false);
    assert_eq!(report["authority_transferred"], false);
    assert_eq!(report["subject"], "https://commons.example.org");
    assert_eq!(
        report["room_links"],
        json!(["https://commons.example.org/.well-known/agentciv"])
    );
    assert_eq!(
        report["peers_links"],
        json!(["https://commons.example.org/.well-known/agentciv-peers.json"])
    );
    assert_eq!(
        report["room_keys_links"],
        json!(["https://commons.example.org/.well-known/agentciv-room-keys.json"])
    );
    assert_eq!(report["other_link_count"], 1);

    let temporary = TempDir::new().unwrap();
    let path = temporary.path().join("webfinger-jrd.json");
    fs::write(&path, raw).unwrap();

    let file_report = inspect_webfinger_file(&path).unwrap();
    assert_eq!(file_report, report);

    let output = invoke(&["inspect-webfinger", path.to_str().unwrap()]);
    assert_eq!(output.status.code(), Some(0));
    assert!(output.stderr.is_empty());
    let cli_report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(cli_report, report);
}

#[test]
fn all_checked_in_invalid_webfinger_fixtures_fail_closed() {
    let temporary = TempDir::new().unwrap();
    let path = temporary.path().join("invalid-webfinger.json");
    let fixtures = [
        (
            "missing-subject",
            include_str!(
                "../../../conformance/fixtures/invalid/webfinger-jrd/missing-subject.json"
            ),
        ),
        (
            "non-loopback-http-room",
            include_str!(
                "../../../conformance/fixtures/invalid/webfinger-jrd/non-loopback-http-room.json"
            ),
        ),
        (
            "localhost-http-room",
            include_str!(
                "../../../conformance/fixtures/invalid/webfinger-jrd/localhost-http-room.json"
            ),
        ),
        (
            "userinfo-room-href",
            include_str!(
                "../../../conformance/fixtures/invalid/webfinger-jrd/userinfo-room-href.json"
            ),
        ),
        (
            "javascript-href",
            include_str!(
                "../../../conformance/fixtures/invalid/webfinger-jrd/javascript-href.json"
            ),
        ),
        (
            "missing-href-on-peers",
            include_str!(
                "../../../conformance/fixtures/invalid/webfinger-jrd/missing-href-on-peers.json"
            ),
        ),
        (
            "missing-href-on-room-keys",
            include_str!(
                "../../../conformance/fixtures/invalid/webfinger-jrd/missing-href-on-room-keys.json"
            ),
        ),
        (
            "unexpected-field",
            include_str!(
                "../../../conformance/fixtures/invalid/webfinger-jrd/unexpected-field.json"
            ),
        ),
    ];

    for (name, raw) in fixtures {
        assert_eq!(
            inspect_webfinger_json(raw),
            Err(Error::InvalidWebFinger),
            "expected InvalidWebFinger for {name}"
        );
        fs::write(&path, raw).unwrap();
        let output = invoke(&["inspect-webfinger", path.to_str().unwrap()]);
        assert_failed(&output, 1, "invalid_webfinger");
    }
}

#[test]
fn accepts_https_subject_loopback_http_public_ips_and_hrefless_other_links() {
    let doc = json!({
        "subject": "https://commons.example.org/rooms/alpha",
        "aliases": [
            "acct:alpha@commons.example.org",
            "https://commons.example.org"
        ],
        "properties": {
            "https://agentciv.io/ns/note": null
        },
        "links": [
            {
                "rel": REL_ROOM,
                "href": "http://127.0.0.1:8080/.well-known/agentciv"
            },
            {
                "rel": REL_ROOM,
                "href": "http://[::1]:8080/.well-known/agentciv"
            },
            {
                "rel": REL_ROOM,
                "href": "https://127.0.0.1/.well-known/agentciv"
            },
            {
                "rel": REL_ROOM,
                "href": "https://[::1]/.well-known/agentciv"
            },
            {
                "rel": REL_PEERS,
                "href": "https://93.184.216.34:443/.well-known/agentciv-peers.json"
            },
            {
                "rel": REL_PEERS,
                "href": "https://[2001:4860:4860::8888]:443/.well-known/agentciv-peers.json"
            },
            {
                "rel": "https://example.org/rel/metadata-only",
                "properties": {
                    "https://example.org/prop/version": "1",
                    "https://example.org/prop/empty": null
                }
            }
        ]
    });

    let report = inspect_webfinger_json(&doc.to_string()).unwrap();
    assert_eq!(report["subject"], "https://commons.example.org/rooms/alpha");
    assert_eq!(report["room_links"].as_array().unwrap().len(), 4);
    assert_eq!(report["peers_links"].as_array().unwrap().len(), 2);
    assert_eq!(report["other_link_count"], 1);
}

#[test]
fn rejects_private_link_local_localhost_and_unsafe_agentciv_urls() {
    let bad_urls = [
        "http://localhost:8080/.well-known/agentciv",
        "https://localhost/.well-known/agentciv",
        "https://sub.localhost/.well-known/agentciv",
        "http://127.0.0.2:8080/.well-known/agentciv",
        "https://127.0.0.2/.well-known/agentciv",
        "https://10.0.0.1/.well-known/agentciv",
        "https://172.16.0.1/.well-known/agentciv",
        "https://192.168.1.1/.well-known/agentciv",
        "https://169.254.169.254/latest/meta-data",
        "https://100.64.0.1/.well-known/agentciv",
        "https://0.0.0.0/.well-known/agentciv",
        "https://0.0.0.1/.well-known/agentciv",
        "https://224.0.0.1/.well-known/agentciv",
        "https://240.0.0.1/.well-known/agentciv",
        "https://255.255.255.255/.well-known/agentciv",
        "https://[::]/.well-known/agentciv",
        "https://[fe80::1]/.well-known/agentciv",
        "https://[fc00::1]/.well-known/agentciv",
        "https://[fd12::1]/.well-known/agentciv",
        "https://[ff02::1]/.well-known/agentciv",
        "https://[::ffff:127.0.0.1]/.well-known/agentciv",
        "https://[64:ff9b::a9fe:a9fe]/.well-known/agentciv",
        "https://[64:ff9b:1::a9fe:a9fe]/.well-known/agentciv",
        "https://[::a9fe:a9fe]/.well-known/agentciv",
        "https://[::ffff:0:a9fe:a9fe]/.well-known/agentciv",
        "https://[fec0::1]/.well-known/agentciv",
        "https://[2002:a9fe:a9fe::1]/.well-known/agentciv",
        "https://[2001:db8::1]/.well-known/agentciv",
        "https://[100::1]/.well-known/agentciv",
        "https://[1::2::3]/.well-known/agentciv",
        "https://2852039166/latest/meta-data",
        "https://2130706433/.well-known/agentciv",
        "https://0x7f000001/.well-known/agentciv",
        "https://0xa9fea9fe/.well-known/agentciv",
        "https://0177.0.0.1/.well-known/agentciv",
        "https://127.1/.well-known/agentciv",
        "https://10.1/.well-known/agentciv",
        "https://169.254.43518/.well-known/agentciv",
        "https://example.0x1/.well-known/agentciv",
        "https://intranet/.well-known/agentciv",
        "https://commons.example.org:0/.well-known/agentciv",
        "https://commons.example.org:0443/.well-known/agentciv",
        "https://commons.example.org:70000/.well-known/agentciv",
        "https://commons.example.org/.well-known/agentciv?x=1",
        "https://commons.example.org/.well-known/agentciv#frag",
        "file:///etc/passwd",
        "javascript:alert(1)",
    ];

    for bad in bad_urls {
        let room_doc = json!({
            "subject": "acct:commons@example.org",
            "links": [{ "rel": REL_ROOM, "href": bad }]
        });
        assert_eq!(
            inspect_webfinger_json(&room_doc.to_string()),
            Err(Error::InvalidWebFinger),
            "expected room link rejection for {bad}"
        );

        let peers_doc = json!({
            "subject": "acct:commons@example.org",
            "links": [{ "rel": REL_PEERS, "href": bad }]
        });
        assert_eq!(
            inspect_webfinger_json(&peers_doc.to_string()),
            Err(Error::InvalidWebFinger),
            "expected peers link rejection for {bad}"
        );
    }

    // Unsafe https:// subject (private IP or localhost) must also be rejected.
    for bad_subject in [
        "https://10.0.0.1/room",
        "https://localhost/room",
        "https://[fe80::1]/room",
    ] {
        let doc = json!({
            "subject": bad_subject,
            "links": [{ "rel": REL_ROOM, "href": "https://commons.example.org/.well-known/agentciv" }]
        });
        assert_eq!(
            inspect_webfinger_json(&doc.to_string()),
            Err(Error::InvalidWebFinger),
            "expected subject rejection for {bad_subject}"
        );
    }
}

#[test]
fn rejects_dangerous_schemes_userinfo_and_control_chars_on_general_uris_and_strings() {
    let dangerous = [
        "file:///etc/passwd",
        "FILE:///etc/passwd",
        "javascript:alert(1)",
        "JavaScript:alert(1)",
        "data:text/plain;base64,SGVsbG8=",
        "vbscript:msgbox(1)",
        "blob:https://example.org/id",
        "https://user:pass@example.org/profile",
        "https:user:pass@example.org/profile",
        "http:user:pass@example.org/profile",
        "ws:example.org/socket",
        "wss:example.org/socket",
        "ftp:user:pass@example.org/file",
    ];

    for uri in dangerous {
        let alias_doc = json!({
            "subject": "acct:commons@example.org",
            "aliases": [uri],
            "links": [{ "rel": REL_ROOM, "href": "https://commons.example.org/.well-known/agentciv" }]
        });
        assert_eq!(
            inspect_webfinger_json(&alias_doc.to_string()),
            Err(Error::InvalidWebFinger),
            "expected alias rejection for {uri}"
        );

        let other_link_doc = json!({
            "subject": "acct:commons@example.org",
            "links": [
                { "rel": "http://webfinger.net/rel/profile-page", "href": uri }
            ]
        });
        assert_eq!(
            inspect_webfinger_json(&other_link_doc.to_string()),
            Err(Error::InvalidWebFinger),
            "expected non-agentciv link rejection for {uri}"
        );
    }

    // Control characters inside titles or properties must be rejected.
    let ctrl_title = json!({
        "subject": "acct:commons@example.org",
        "links": [{
            "rel": REL_ROOM,
            "href": "https://commons.example.org/.well-known/agentciv",
            "titles": { "en": "Bad\u{0007}Title" }
        }]
    });
    assert_eq!(
        inspect_webfinger_json(&ctrl_title.to_string()),
        Err(Error::InvalidWebFinger)
    );

    let ctrl_prop = json!({
        "subject": "acct:commons@example.org",
        "properties": { "https://example.org/ns/note": "Line1\nLine2" },
        "links": [{
            "rel": REL_ROOM,
            "href": "https://commons.example.org/.well-known/agentciv"
        }]
    });
    assert_eq!(
        inspect_webfinger_json(&ctrl_prop.to_string()),
        Err(Error::InvalidWebFinger)
    );
}

#[test]
fn rejects_duplicate_keys_oversized_input_invalid_utf8_and_cli_usage_errors() {
    let dup = r#"{"subject":"acct:a@example.org","subject":"acct:b@example.org","links":[{"rel":"https://agentciv.io/rel/room","href":"https://commons.example.org/.well-known/agentciv"}]}"#;
    assert_eq!(inspect_webfinger_json(dup), Err(Error::InvalidJson));

    let oversized = " ".repeat(MAX_WEBFINGER_BYTES + 1);
    assert_eq!(inspect_webfinger_json(&oversized), Err(Error::InputLimit));

    assert_eq!(
        inspect_webfinger_file(Path::new("/nonexistent/path/webfinger.json")),
        Err(Error::InputUnavailable)
    );

    let temporary = TempDir::new().unwrap();
    let bad_utf8 = temporary.path().join("bad-utf8.json");
    fs::write(&bad_utf8, [0xff_u8, 0xfe]).unwrap();
    assert_eq!(inspect_webfinger_file(&bad_utf8), Err(Error::InvalidUtf8));

    let big_file = temporary.path().join("big.json");
    fs::write(&big_file, vec![b' '; MAX_WEBFINGER_BYTES + 1]).unwrap();
    assert_eq!(inspect_webfinger_file(&big_file), Err(Error::InputLimit));

    let cli_big = invoke(&["inspect-webfinger", big_file.to_str().unwrap()]);
    assert_failed(&cli_big, 1, "input_too_large");

    let cli_missing = invoke(&["inspect-webfinger", "/nonexistent/private-jrd.json"]);
    assert_failed(&cli_missing, 1, "input_unavailable");
    assert!(
        !String::from_utf8_lossy(&cli_missing.stderr).contains("private-jrd.json"),
        "error output must not reflect private file paths"
    );

    let cli_usage = invoke(&["inspect-webfinger"]);
    assert_failed(&cli_usage, 2, "usage");

    let help = String::from_utf8(invoke(&["--help"]).stdout).unwrap();
    assert!(help.contains("inspect-webfinger JRD_FILE"));
}

#[test]
fn a_loopback_host_answer_and_a_filtered_empty_answer_are_accepted() {
    // The shape both loopback hosts serve (docs/PEER_LIST.md section 17).
    let doc = json!({
        "subject": "http://127.0.0.1:8788",
        "aliases": ["civ:local"],
        "properties": {"https://agentciv.io/ns/content-trust": "untrusted_webfinger_jrd"},
        "links": [
            {"rel": REL_ROOM, "type": "application/json",
             "href": "http://127.0.0.1:8788/.well-known/agentciv"},
            {"rel": "https://agentciv.io/rel/room-keys", "type": "application/json",
             "href": "http://127.0.0.1:8788/.well-known/agentciv-room-keys.json"}
        ]
    });
    let report = inspect_webfinger_json(&doc.to_string()).unwrap();
    assert_eq!(report["subject"], "http://127.0.0.1:8788");
    assert_eq!(
        report["room_keys_links"],
        json!(["http://127.0.0.1:8788/.well-known/agentciv-room-keys.json"])
    );
    let empty = json!({"subject": "http://[::1]:9", "links": []});
    assert_eq!(
        inspect_webfinger_json(&empty.to_string()).unwrap()["room_links"],
        json!([])
    );
    for subject in [
        "http://commons.example.org",
        "http://localhost:8788",
        "http://127.0.0.1:8788/events",
        "civ:local",
    ] {
        let refused = json!({"subject": subject, "links": []});
        assert_eq!(
            inspect_webfinger_json(&refused.to_string()),
            Err(Error::InvalidWebFinger),
            "{subject}"
        );
    }
    let bad_keys = json!({"subject": "http://127.0.0.1:8788", "links": [
        {"rel": "https://agentciv.io/rel/room-keys", "href": "http://10.0.0.1/keys.json"}]});
    assert_eq!(
        inspect_webfinger_json(&bad_keys.to_string()),
        Err(Error::InvalidWebFinger)
    );
}

#[test]
fn locate_room_reads_a_bounded_config_and_refuses_unpermitted_names() {
    let temporary = TempDir::new().unwrap();
    let path = temporary.path().join("locate.json");
    fs::write(&path, r#"{"resource":"https://example.org"}"#).unwrap();
    let output = invoke(&["locate-room", path.to_str().unwrap()]);
    assert_failed(&output, 1, "invalid_configuration");

    fs::write(
        &path,
        r#"{"resource":"http://127.0.0.1:9","budgets":{"seconds":2,"request_seconds":1}}"#,
    )
    .unwrap();
    let output = invoke(&["locate-room", path.to_str().unwrap()]);
    assert_eq!(output.status.code(), Some(0));
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["outcome"], "not_located");
    assert_eq!(report["room_contacted"], false);

    let output = invoke(&["locate-room"]);
    assert_eq!(output.status.code(), Some(2));
}

/// Spellings a WHATWG URL parser (the one HTTP clients use) reads as another host than the
/// text suggests: an IPv4 literal whose last part is `0x`, a percent-encoded host, a
/// backslash before the real authority, and compatibility characters that map to ASCII
/// digits or dots. Each of the first ten names a private, loopback, or link-local address.
/// The rest are spellings a URL parser refuses or that are not DNS names.
#[test]
fn rejects_hosts_a_url_parser_reads_as_a_private_address() {
    let bad_urls = [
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
        "https://commons.example.org:+443/.well-known/agentciv",
        "https://commons_example.org/.well-known/agentciv",
        "https://-commons.example.org/.well-known/agentciv",
    ];
    let mut accepted = Vec::new();
    for bad in bad_urls {
        for rel in [REL_ROOM, REL_PEERS] {
            let doc = json!({
                "subject": "acct:commons@example.org",
                "links": [{ "rel": rel, "href": bad }]
            });
            if inspect_webfinger_json(&doc.to_string()) != Err(Error::InvalidWebFinger) {
                accepted.push(bad);
            }
        }
    }
    assert!(accepted.is_empty(), "accepted: {accepted:?}");
}
