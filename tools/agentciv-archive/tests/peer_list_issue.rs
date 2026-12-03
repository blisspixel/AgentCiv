//! Issuing signed peer lists: the library function, the recorded vectors it must reproduce,
//! every refusal, and the `sign-peer-list` command.

use agentciv_archive::issue::files::write_new;
use agentciv_archive::issue::{IssueError, MlDsaRandomness, SealKey};
use agentciv_archive::peer_list::{
    MAX_PEER_LIST_BYTES, PeerListError, PeerListOptions, verify_peer_list,
};
use agentciv_archive::peer_list_issue::{
    PeerListIssueError, SignPeerListOptions, peer_list_algorithm_allowed, sign_peer_list,
};
use agentciv_archive::timestamp::parse_utc_seconds;
use agentciv_archive::{DefaultSealVerifier, PQ_SEAL_ENABLED, SealAlgorithm};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const VECTORS: &str = include_str!("../../../conformance/vectors/peer-list-vectors.json");
const CREATED_AT: &str = "2026-12-01T00:00:00Z";
const NOW: &str = "2026-12-02T00:00:00Z";

fn now() -> i64 {
    parse_utc_seconds(NOW).unwrap()
}

fn at(now: i64) -> SignPeerListOptions<'static> {
    SignPeerListOptions {
        now,
        previous: None,
        randomness: MlDsaRandomness::Hedged,
    }
}

fn unhex(text: &str) -> Vec<u8> {
    (0..text.len())
        .step_by(2)
        .map(|index| u8::from_str_radix(&text[index..index + 2], 16).unwrap())
        .collect()
}

fn ed25519_key(label: &str) -> SealKey {
    let secret = Sha256::digest(label.as_bytes());
    SealKey::from_private_key(SealAlgorithm::Ed25519, &secret, CREATED_AT).unwrap()
}

/// The key the vector file records under `name`, rebuilt from its published test seeds.
fn vector_key(vectors: &Value, name: &str) -> SealKey {
    let key = &vectors["keys"][name];
    let part = |field: &str| key[field].as_str().map(unhex).unwrap_or_default();
    let (alg, private) = match key["alg"].as_str().unwrap() {
        "ed25519" => (SealAlgorithm::Ed25519, part("ed25519_secret_hex")),
        "ml-dsa-65" => (SealAlgorithm::MlDsa65, part("ml_dsa_65_seed_hex")),
        _ => {
            let mut private = part("ml_dsa_65_seed_hex");
            private.extend(part("ed25519_secret_hex"));
            (SealAlgorithm::Ed25519MlDsa65, private)
        }
    };
    let built = SealKey::from_private_key(alg, &private, CREATED_AT).unwrap();
    assert_eq!(built.key_id(), key["key_id"], "{name}");
    built
}

fn draft() -> Value {
    json!({
        "list_version": "agentciv-peer-list/0.1-draft",
        "content_trust": "untrusted_peer_list",
        "outside_systems": "not_granted",
        "publisher_world_id": "civ:example-commons.01",
        "publisher_origin": "https://commons.example.org",
        "sequence": 3,
        "issued_at": "2026-12-01T00:00:00Z",
        "not_after": "2026-12-08T00:00:00Z",
        "entries": [entry(0)]
    })
}

fn entry(index: usize) -> Value {
    json!({
        "peer_origin": format!("https://room{index}.example.net"),
        "discovery_url": format!("https://room{index}.example.net/.well-known/agentciv"),
        "consent": {
            "method": "peer_operator_agreed",
            "obtained_at": "2026-11-30T12:00:00Z",
            "statement": "Synthetic test entry; the operator of this made-up room agreed."
        }
    })
}

fn refused(draft: &str, key: &SealKey, options: &SignPeerListOptions<'_>) -> &'static str {
    sign_peer_list(draft, key, options).unwrap_err().code()
}

#[test]
fn issuing_reproduces_the_recorded_vectors_byte_for_byte() {
    let vectors: Value = serde_json::from_str(VECTORS).unwrap();
    let mut checked = 0;
    for (case_id, signers) in [
        ("valid-ed25519", vec!["room_c"]),
        ("valid-empty-list", vec!["room_c"]),
        ("valid-composite", vec!["room_a"]),
        ("valid-ml-dsa-65", vec!["room_d"]),
        ("valid-rotation-cross-signed", vec!["room_a", "room_b"]),
    ] {
        let case = vectors["cases"]
            .as_array()
            .unwrap()
            .iter()
            .find(|case| case["id"] == case_id)
            .unwrap();
        if !case["requires_feature"].is_null() && !PQ_SEAL_ENABLED {
            continue;
        }
        let recorded = case["list_json"].as_str().unwrap();
        let mut unsigned: Value = serde_json::from_str(recorded).unwrap();
        unsigned.as_object_mut().unwrap().remove("signatures");
        // Each signer adds one signature to the previous signer's output.
        let mut text = unsigned.to_string();
        for name in signers {
            let options = SignPeerListOptions {
                now: now(),
                previous: None,
                randomness: MlDsaRandomness::ZeroForTestVectors,
            };
            text = sign_peer_list(&text, &vector_key(&vectors, name), &options)
                .unwrap()
                .file;
        }
        assert_eq!(text, format!("{recorded}\n"), "{case_id}");
        checked += 1;
    }
    assert_eq!(checked, if PQ_SEAL_ENABLED { 5 } else { 2 });
}

#[test]
fn a_signed_list_verifies_and_the_report_holds_public_values_only() {
    let algorithms: &[SealAlgorithm] = if PQ_SEAL_ENABLED {
        &[
            SealAlgorithm::Ed25519,
            SealAlgorithm::MlDsa65,
            SealAlgorithm::Ed25519MlDsa65,
        ]
    } else {
        &[SealAlgorithm::Ed25519]
    };
    for alg in algorithms {
        let private = Sha256::digest(format!("peer list issue test {}", alg.as_str()).as_bytes());
        let private = match alg {
            SealAlgorithm::Ed25519MlDsa65 => [private.as_slice(), private.as_slice()].concat(),
            _ => private.to_vec(),
        };
        let key = SealKey::from_private_key(*alg, &private, CREATED_AT).unwrap();
        let issued = sign_peer_list(&draft().to_string(), &key, &at(now())).unwrap();
        let report = &issued.report;
        assert!(report.issued && report.self_verified && !report.rollback_checked);
        assert!(!report.listing_is_endorsement && !report.consent_verified);
        assert!(!report.peers_contacted && !report.authority_transferred);
        assert_eq!(report.sequence, 3);
        assert_eq!(report.entry_count, 1);
        assert_eq!(report.signed_with.key_id, key.key_id());
        assert_eq!(report.signatures, vec![report.signed_with.clone()]);
        assert_eq!(report.room_key.alg, *alg);
        assert_eq!(
            agentciv_archive::decode_base64_canonical(&report.room_key.public_key_b64).unwrap(),
            key.pubkey()
        );
        assert_eq!(report.pq_seal_feature_enabled, PQ_SEAL_ENABLED);
        let private_b64 = agentciv_archive::encode_base64(&private);
        let printed = serde_json::to_string(report).unwrap();
        assert!(!printed.contains(&private_b64) && !issued.file.contains(&private_b64));
        assert!(issued.file.ends_with("}\n"));
        let pins = [key.key_id().to_owned()];
        let verified = verify_peer_list(
            &issued.file,
            &PeerListOptions {
                now: now(),
                trusted_key_ids: &pins,
                previous: None,
                expect_origin: Some("https://commons.example.org"),
                expect_world_id: Some("civ:example-commons.01"),
            },
            &DefaultSealVerifier,
        )
        .unwrap();
        assert!(verified.signer_pinned);
        assert_eq!(verified.content_sha256, report.content_sha256);
    }
}

#[test]
fn a_second_key_cross_signs_and_a_repeated_or_fifth_signer_is_refused() {
    let first = ed25519_key("rotation old");
    let second = ed25519_key("rotation new");
    let once = sign_peer_list(&draft().to_string(), &first, &at(now())).unwrap();
    let twice = sign_peer_list(&once.file, &second, &at(now())).unwrap();
    assert_eq!(twice.report.signatures.len(), 2);
    assert_eq!(twice.report.signatures[0].key_id, first.key_id());
    assert_eq!(twice.report.signed_with.key_id, second.key_id());
    assert_eq!(twice.report.content_sha256, once.report.content_sha256);
    assert_eq!(
        refused(&twice.file, &first, &at(now())),
        "duplicate_signer",
        "one key signs a list once"
    );
    let mut text = twice.file;
    for label in ["third", "fourth"] {
        text = sign_peer_list(&text, &ed25519_key(label), &at(now()))
            .unwrap()
            .file;
    }
    assert_eq!(
        refused(&text, &ed25519_key("fifth"), &at(now())),
        "invalid_peer_list_schema",
        "at most four signatures"
    );
    // A signature already on the draft must still verify: here its content was changed.
    let mut tampered: Value = serde_json::from_str(&once.file).unwrap();
    tampered["sequence"] = json!(4);
    assert_eq!(
        refused(&tampered.to_string(), &second, &at(now())),
        "cryptographic_verification_failed"
    );
}

#[test]
fn drafts_that_fail_the_contract_are_refused_with_the_verifier_codes() {
    let key = ed25519_key("refusals");
    let edit = |change: &dyn Fn(&mut Value)| {
        let mut value = draft();
        change(&mut value);
        value.to_string()
    };
    let not_after = parse_utc_seconds("2026-12-08T00:00:00Z").unwrap();
    let issued_at = parse_utc_seconds("2026-12-01T00:00:00Z").unwrap();
    let plain = draft().to_string();
    assert!(sign_peer_list(&plain, &key, &at(not_after)).is_ok());
    assert_eq!(refused(&plain, &key, &at(not_after + 1)), "expired");
    assert!(sign_peer_list(&plain, &key, &at(issued_at - 300)).is_ok());
    assert_eq!(refused(&plain, &key, &at(issued_at - 301)), "not_yet_valid");

    let over_cap = edit(&|value| {
        value["entries"] = (0..33).map(entry).collect();
    });
    let cases: Vec<(String, &str)> = vec![
        (over_cap, "invalid_peer_list_schema"),
        (
            edit(&|value| value["not_after"] = json!("2027-01-01T00:00:00Z")),
            "validity_window_too_long",
        ),
        (
            edit(&|value| value["not_after"] = json!("2026-12-01T00:00:00Z")),
            "invalid_validity_window",
        ),
        (
            edit(&|value| value["issued_at"] = json!("1969-12-31T23:59:59Z")),
            "invalid_timestamp",
        ),
        (
            edit(&|value| value["sequence"] = json!(0)),
            "invalid_peer_list_schema",
        ),
        (
            edit(&|value| value["score"] = json!(5)),
            "invalid_peer_list_schema",
        ),
        (
            edit(&|value| value["entries"][0]["note"] = json!("two\nlines")),
            "invalid_peer_list_schema",
        ),
        (
            edit(&|value| value["publisher_origin"] = json!("https://commons.example.org:443")),
            "non_canonical_origin",
        ),
        (
            edit(&|value| {
                value["entries"][0]["peer_origin"] = json!("https://commons.example.org");
                value["entries"][0]["discovery_url"] = json!("https://commons.example.org/d");
            }),
            "self_listed",
        ),
        (
            edit(&|value| {
                value["entries"][0]["consent"]["obtained_at"] = json!("2026-12-01T00:00:01Z");
            }),
            "consent_after_issue",
        ),
        (
            edit(&|value| {
                value.as_object_mut().unwrap().remove("entries");
            }),
            "invalid_peer_list_schema",
        ),
        ("[]".to_owned(), "invalid_peer_list_schema"),
        ("{".to_owned(), "invalid_json"),
        (
            plain.replacen("\"sequence\":3", "\"sequence\":3,\"sequence\":4", 1),
            "invalid_json",
        ),
    ];
    for (text, code) in cases {
        assert_eq!(refused(&text, &key, &at(now())), code, "{text}");
    }
}

#[test]
fn a_draft_over_the_byte_cap_is_refused() {
    let key = ed25519_key("oversize");
    let plain = draft().to_string();
    let padded = |length: usize| format!("{plain}{}", " ".repeat(length - plain.len()));
    assert!(sign_peer_list(&padded(MAX_PEER_LIST_BYTES), &key, &at(now())).is_ok());
    assert_eq!(
        refused(&padded(MAX_PEER_LIST_BYTES + 1), &key, &at(now())),
        "peer_list_too_large"
    );
}

#[test]
fn the_previous_list_stops_a_rollback_and_a_reused_sequence() {
    let key = ed25519_key("rollback");
    let published = sign_peer_list(&draft().to_string(), &key, &at(now()))
        .unwrap()
        .file;
    let against = SignPeerListOptions {
        now: now(),
        previous: Some(&published),
        randomness: MlDsaRandomness::Hedged,
    };
    let with_sequence = |sequence: u64, entries: usize| {
        let mut value = draft();
        value["sequence"] = json!(sequence);
        value["entries"] = (0..entries).map(entry).collect();
        value.to_string()
    };
    let next = sign_peer_list(&with_sequence(4, 2), &key, &against).unwrap();
    assert!(next.report.rollback_checked);
    assert!(sign_peer_list(&with_sequence(3, 1), &key, &against).is_ok());
    assert_eq!(
        refused(&with_sequence(2, 1), &key, &against),
        "sequence_rollback"
    );
    assert_eq!(
        refused(&with_sequence(3, 2), &key, &against),
        "sequence_reused"
    );
    let unparsable = SignPeerListOptions {
        previous: Some("{}"),
        ..against
    };
    assert_eq!(
        refused(&with_sequence(4, 1), &key, &unparsable),
        "invalid_previous_list"
    );
}

#[test]
fn only_peer_list_algorithms_may_sign() {
    assert!(peer_list_algorithm_allowed(SealAlgorithm::Ed25519));
    assert!(peer_list_algorithm_allowed(SealAlgorithm::MlDsa65));
    assert!(peer_list_algorithm_allowed(SealAlgorithm::Ed25519MlDsa65));
    assert!(!peer_list_algorithm_allowed(SealAlgorithm::SlhDsaSha2_128s));
    for (error, code) in [
        (
            PeerListIssueError::KeyAlgorithmNotAllowed,
            "peer_list_key_algorithm_not_allowed",
        ),
        (
            PeerListIssueError::Signing(IssueError::RandomnessUnavailable),
            "randomness_unavailable",
        ),
        (PeerListIssueError::List(PeerListError::Expired), "expired"),
    ] {
        assert_eq!(error.code(), code);
        assert_eq!(error.to_string(), code);
    }
    if PQ_SEAL_ENABLED {
        let seeds = Sha256::digest(b"peer list issue slh seeds");
        let mut material = seeds.to_vec();
        material.extend_from_slice(&seeds[..16]);
        let key = SealKey::generate_with(SealAlgorithm::SlhDsaSha2_128s, CREATED_AT, |buffer| {
            buffer.copy_from_slice(&material);
            Ok(())
        })
        .unwrap();
        assert_eq!(
            refused(&draft().to_string(), &key, &at(now())),
            "peer_list_key_algorithm_not_allowed"
        );
    }
}

// ---------------------------------------------------------------------------
// Command line
// ---------------------------------------------------------------------------

fn cli(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_agentciv-archive"))
        .args(args)
        .output()
        .unwrap()
}

fn path_str(path: &Path) -> &str {
    path.to_str().unwrap()
}

fn fails_with(output: &Output, code: &str) {
    assert!(!output.status.success());
    assert!(output.stdout.is_empty());
    assert_eq!(String::from_utf8_lossy(&output.stderr).trim_end(), code);
}

struct Workspace {
    dir: tempfile::TempDir,
}

impl Workspace {
    fn new() -> Self {
        let workspace = Self {
            dir: tempfile::tempdir().unwrap(),
        };
        fs::write(workspace.path("draft.json"), draft().to_string()).unwrap();
        workspace
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    fn key(&self, name: &str, key: &SealKey) -> PathBuf {
        let path = self.path(name);
        write_new(&path, key.to_key_file().as_bytes(), true).unwrap();
        path
    }

    fn sign(&self, draft: &str, key: &Path, out: &str, extra: &[&str]) -> Output {
        let (draft, out) = (self.path(draft), self.path(out));
        let mut args = vec![
            "sign-peer-list",
            path_str(&draft),
            path_str(key),
            "--out",
            path_str(&out),
        ];
        args.extend_from_slice(extra);
        cli(&args)
    }
}

#[test]
fn sign_peer_list_writes_a_list_that_verify_peer_list_accepts() {
    let ws = Workspace::new();
    let key = ed25519_key("cli room key");
    let key_path = ws.key("room.key.json", &key);
    let output = ws.sign("draft.json", &key_path, "peers.json", &["--now", NOW]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(output.stderr.is_empty());
    let stdout = String::from_utf8(output.stdout).unwrap();
    let key_file: Value = serde_json::from_str(&fs::read_to_string(&key_path).unwrap()).unwrap();
    let private = key_file["private_key_b64"].as_str().unwrap();
    assert!(!stdout.contains(private) && !stdout.contains("private_key"));
    let report: Value = serde_json::from_str(&stdout).unwrap();
    let out = ws.path("peers.json");
    assert_eq!(report["issued"], true);
    assert_eq!(report["self_verified"], true);
    assert_eq!(report["written"], path_str(&out));
    assert_eq!(report["signed_with"]["key_id"], key.key_id());
    assert_eq!(report["room_key"]["public_key_b64"], key_file["pubkey_b64"]);
    assert_eq!(report["consent_verified"], false);
    let written = fs::read_to_string(&out).unwrap();
    assert!(!written.contains(private));
    assert_eq!(
        report["file_sha256"],
        Sha256::digest(written.as_bytes())
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>()
    );
    let verified = cli(&[
        "verify-peer-list",
        path_str(&out),
        "--now",
        NOW,
        "--trusted-key-id",
        key.key_id(),
        "--expect-origin",
        "https://commons.example.org",
    ]);
    assert!(verified.status.success());
    let verified: Value = serde_json::from_slice(&verified.stdout).unwrap();
    assert_eq!(verified["signer_pinned"], true);
    assert_eq!(verified["content_sha256"], report["content_sha256"]);

    // The next sequence, checked against the list just published.
    let mut next = draft();
    next["sequence"] = json!(4);
    fs::write(ws.path("next.json"), next.to_string()).unwrap();
    let previous = path_str(&out).to_owned();
    let output = ws.sign(
        "next.json",
        &key_path,
        "peers-4.json",
        &["--now", NOW, "--previous", &previous],
    );
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["rollback_checked"], true);
    assert_eq!(report["sequence"], 4);
    let mut older = draft();
    older["sequence"] = json!(2);
    fs::write(ws.path("older.json"), older.to_string()).unwrap();
    fails_with(
        &ws.sign(
            "older.json",
            &key_path,
            "peers-2.json",
            &["--now", NOW, "--previous", &previous],
        ),
        "sequence_rollback",
    );
    assert!(!ws.path("peers-2.json").exists());
}

#[test]
fn sign_peer_list_refuses_and_writes_nothing() {
    let ws = Workspace::new();
    let key = ed25519_key("cli refusals");
    let key_path = ws.key("room.key.json", &key);
    let now = ["--now", NOW];

    // An existing output is never replaced, whatever it holds.
    fs::write(ws.path("taken.json"), "keep me").unwrap();
    fails_with(
        &ws.sign("draft.json", &key_path, "taken.json", &now),
        "output_exists",
    );
    assert_eq!(
        fs::read_to_string(ws.path("taken.json")).unwrap(),
        "keep me"
    );

    fails_with(
        &ws.sign(
            "draft.json",
            &key_path,
            "out.json",
            &["--now", "2026-12-08T00:00:01Z"],
        ),
        "expired",
    );
    fails_with(
        &ws.sign("draft.json", &key_path, "out.json", &["--now", "soon"]),
        "invalid_evaluation_time",
    );
    fails_with(
        &ws.sign("missing.json", &key_path, "out.json", &now),
        "input_unreadable",
    );
    fails_with(
        &ws.sign("draft.json", &ws.path("no.key.json"), "out.json", &now),
        "key_file_unreadable",
    );
    fails_with(
        &ws.sign("draft.json", &ws.path("draft.json"), "out.json", &now),
        if cfg!(unix) {
            "key_file_permissions_too_open"
        } else {
            "invalid_key_file"
        },
    );
    fails_with(
        &ws.sign(
            "draft.json",
            &key_path,
            "out.json",
            &[
                "--now",
                NOW,
                "--previous",
                path_str(&ws.path("missing.json")),
            ],
        ),
        "invalid_previous_list",
    );

    let oversize = format!("{}{}", draft(), " ".repeat(MAX_PEER_LIST_BYTES));
    fs::write(ws.path("oversize.json"), oversize).unwrap();
    fails_with(
        &ws.sign("oversize.json", &key_path, "out.json", &now),
        "peer_list_too_large",
    );
    let mut crowded = draft();
    crowded["entries"] = (0..33).map(entry).collect();
    fs::write(ws.path("crowded.json"), crowded.to_string()).unwrap();
    fails_with(
        &ws.sign("crowded.json", &key_path, "out.json", &now),
        "invalid_peer_list_schema",
    );

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&key_path, fs::Permissions::from_mode(0o640)).unwrap();
        fails_with(
            &ws.sign("draft.json", &key_path, "out.json", &now),
            "key_file_permissions_too_open",
        );
        fs::set_permissions(&key_path, fs::Permissions::from_mode(0o600)).unwrap();
    }

    let usage = |args: &[&str]| {
        let output = cli(args);
        assert!(!output.status.success());
        assert!(String::from_utf8_lossy(&output.stderr).starts_with("usage:"));
    };
    let (draft_path, key_text) = (ws.path("draft.json"), path_str(&key_path).to_owned());
    let draft_text = path_str(&draft_path);
    usage(&["sign-peer-list", draft_text, &key_text]);
    usage(&["sign-peer-list", draft_text, "--out", "x.json"]);
    usage(&["sign-peer-list", draft_text, &key_text, "--out"]);
    usage(&[
        "sign-peer-list",
        draft_text,
        &key_text,
        "--out",
        "a",
        "--out",
        "b",
    ]);
    usage(&[
        "sign-peer-list",
        draft_text,
        &key_text,
        "--out",
        "a",
        "--force",
    ]);
    usage(&[
        "sign-peer-list",
        draft_text,
        &key_text,
        "--out",
        "a",
        "--now",
    ]);
    usage(&[
        "sign-peer-list",
        draft_text,
        &key_text,
        "--out",
        "a",
        "--previous",
    ]);
    assert!(!ws.path("out.json").exists());

    // Keys that cannot sign a peer list in this build are refused before the draft is read.
    if PQ_SEAL_ENABLED {
        let slh = ws.path("slh.key.json");
        let generated = cli(&[
            "keygen",
            "--alg",
            "slh-dsa-sha2-128s",
            "--out",
            path_str(&slh),
        ]);
        assert!(generated.status.success());
        fails_with(
            &ws.sign("draft.json", &slh, "out.json", &now),
            "peer_list_key_algorithm_not_allowed",
        );
    } else {
        let composite = ws.path("composite.key.json");
        let text = fs::read_to_string(&key_path)
            .unwrap()
            .replace("\"ed25519\"", "\"ed25519+ml-dsa-65\"");
        write_new(&composite, text.as_bytes(), true).unwrap();
        fails_with(
            &ws.sign("draft.json", &composite, "out.json", &now),
            "unsupported_algorithm",
        );
    }
    assert!(!ws.path("out.json").exists());
}

#[test]
fn sign_peer_list_with_the_recommended_hybrid_key() {
    if !PQ_SEAL_ENABLED {
        return;
    }
    let ws = Workspace::new();
    let key_path = ws.path("room.key.json");
    let generated = cli(&["keygen", "--out", path_str(&key_path)]);
    assert!(generated.status.success());
    let generated: Value = serde_json::from_slice(&generated.stdout).unwrap();
    assert_eq!(generated["alg"], "ed25519+ml-dsa-65");
    let output = ws.sign("draft.json", &key_path, "peers.json", &["--now", NOW]);
    assert!(output.status.success());
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["signed_with"]["alg"], "ed25519+ml-dsa-65");
    assert_eq!(report["signed_with"]["key_id"], generated["key_id"]);
    assert_eq!(
        report["room_key"]["public_key_b64"],
        generated["pubkey_b64"]
    );
    let verified = cli(&[
        "verify-peer-list",
        path_str(&ws.path("peers.json")),
        "--now",
        NOW,
        "--trusted-key-id",
        generated["key_id"].as_str().unwrap(),
    ]);
    assert!(verified.status.success());
}
