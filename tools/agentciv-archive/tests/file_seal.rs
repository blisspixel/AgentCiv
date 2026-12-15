//! File seals, file seal sets, and the release key set: deterministic vectors from public
//! test keys, round trips, domain separation, and failure paths.
//!
//! Every key here is a public test key from `archive-seal-crypto-vectors.json`. None is a
//! project key, and nothing here seals a real release.
//!
//! Regenerate `conformance/vectors/file-seal-vectors.json` and the matching fixtures with
//! `AGENTCIV_WRITE_FILE_SEAL_VECTORS=1 cargo test -p agentciv-archive --features pq-seal
//! --test file_seal`.

use agentciv_archive::file_seal::{MAX_SUBJECT_NAME_BYTES, valid_subject_name};
use agentciv_archive::issue::{MlDsaRandomness, SealKey, parse_algorithm};
use agentciv_archive::release_keys::{
    CHECK_FAILED, INTRODUCTION_GENESIS, INTRODUCTION_VERIFIED, MAX_RELEASE_KEY_SET_BYTES,
    NO_RELEASE_KEY_SUMMARY, RETIREMENT_NOT_RETIRED, RETIREMENT_VERIFIED,
    RETIREMENT_WITHOUT_STATEMENT, REVOCATION_NOT_REVOKED, REVOCATION_VERIFIED,
    REVOCATION_WITHOUT_STATEMENT,
};
use agentciv_archive::{
    DefaultSealVerifier, FILE_SEAL_PREIMAGE_VERSION, FILE_SEAL_VERSION, FileSealError,
    FileSealExpectation, FileSealOptions, FileSealPurpose, KEY_STATEMENT_VERSION, MAX_SEAL_BYTES,
    MAX_SEAL_SET_MEMBERS, MAX_SUBJECT_BYTES, PQ_SEAL_ENABLED, PREIMAGE_VERSION,
    RELEASE_KEYS_VERSION, SealAlgorithm, SealError, SealVerifier, build_file_seal_preimage,
    build_seal_preimage, check_file_seal, decode_base64_canonical, encode_base64, issue_file_seal,
    parse_file_seal, parse_release_key_set, verify_file_seal, verify_file_seal_set,
    verify_release_key_set,
};
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fs;

const ROOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");
const VECTORS: &str = include_str!("../../../conformance/vectors/file-seal-vectors.json");
const CRYPTO_VECTORS: &str =
    include_str!("../../../conformance/vectors/archive-seal-crypto-vectors.json");
const FORMAT: &str = "agentciv-file-seal-vectors/0.1";
const SUBJECT_NAME: &str = "SHA256SUMS";
const CREATED_AT: &str = "2026-12-01T00:00:00Z";
const NOT_BEFORE: &str = "2026-12-01T00:00:00Z";
const SEALED_AT: &str = "2026-12-02T00:00:00Z";
const TEST_NOTE: &str = "Public test key from archive-seal-crypto-vectors; not a project key.";
const PQ: &str = "pq-seal";
const MANIFEST: FileSealPurpose = FileSealPurpose::ReleaseManifest;
const STATEMENT: FileSealPurpose = FileSealPurpose::ReleaseKeyStatement;
const TRANSITION: &str = "transitions/0001-add-second-test-key.json";
const RETIREMENT: &str = "transitions/0002-retire-second-test-key.json";
const REVOCATION: &str = "revocations/0001-revoke-second-test-key.json";

type Tree = BTreeMap<String, String>;

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn sha256(bytes: &[u8]) -> String {
    hex(&Sha256::digest(bytes))
}

fn unhex(text: &str) -> Vec<u8> {
    (0..text.len())
        .step_by(2)
        .map(|index| u8::from_str_radix(&text[index..index + 2], 16).unwrap())
        .collect()
}

/// A synthetic manifest in the `SHA256SUMS` layout. It names no real release asset.
fn subject() -> String {
    [
        "agentciv-archive-v0.0.0-synthetic-test-target",
        "SOURCE_COMMIT",
        "VERSION",
    ]
    .iter()
    .map(|name| {
        format!(
            "{}  {name}\n",
            sha256(format!("agentciv-file-seal-vectors synthetic asset {name}").as_bytes())
        )
    })
    .collect()
}

fn key(name: &str) -> SealKey {
    let keys: Value = serde_json::from_str(CRYPTO_VECTORS).unwrap();
    let key = &keys["keys"][name];
    let alg = parse_algorithm(key["alg"].as_str().unwrap()).unwrap();
    let private = [
        "fips205_private_key_hex",
        "rfc10073_private_key_hex",
        "ml_dsa_65_seed_hex",
        "ed25519_secret_hex",
    ]
    .iter()
    .find_map(|field| key[*field].as_str())
    .unwrap();
    SealKey::from_private_key(alg, &unhex(private), CREATED_AT).unwrap()
}

fn options<'a>(purpose: FileSealPurpose, name: &'a str, sealed_at: &'a str) -> FileSealOptions<'a> {
    FileSealOptions {
        purpose,
        subject_name: name,
        sealed_at,
        signer_note: Some(TEST_NOTE),
        randomness: MlDsaRandomness::ZeroForTestVectors,
    }
}

fn seal(bytes: &[u8], key: &SealKey, purpose: FileSealPurpose, name: &str) -> String {
    issue_file_seal(bytes, key, &options(purpose, name, SEALED_AT))
        .unwrap()
        .file
}

fn manifest_seal(key: &SealKey) -> String {
    seal(subject().as_bytes(), key, MANIFEST, SUBJECT_NAME)
}

fn manifest() -> FileSealExpectation<'static> {
    FileSealExpectation {
        purpose: MANIFEST,
        subject_name: SUBJECT_NAME,
    }
}

fn pretty(value: &Value) -> String {
    let mut text = serde_json::to_string_pretty(value).unwrap();
    text.push('\n');
    text
}

fn key_entry(label: &str, key: &SealKey, introduced_by: &str) -> Value {
    json!({"name": label, "alg": key.alg().as_str(), "key_id": key.key_id(),
        "pubkey_b64": encode_base64(key.pubkey()), "not_before": NOT_BEFORE,
        "status": "active", "introduced_by": introduced_by})
}

fn key_set(keys: Vec<Value>) -> String {
    let state = if keys.is_empty() {
        "no_release_key"
    } else {
        "keys_published"
    };
    pretty(&json!({"keyset_version": RELEASE_KEYS_VERSION, "state": state, "keys": keys}))
}

fn add_statement(label: &str, key: &SealKey) -> String {
    pretty(
        &json!({"statement_version": KEY_STATEMENT_VERSION, "action": "add",
        "key": {"name": label, "alg": key.alg().as_str(), "key_id": key.key_id(),
            "pubkey_b64": encode_base64(key.pubkey()), "not_before": NOT_BEFORE},
        "created_at": CREATED_AT,
        "note": "Synthetic test statement; these are public test keys."}),
    )
}

fn retire_statement(key: &SealKey) -> String {
    pretty(
        &json!({"statement_version": KEY_STATEMENT_VERSION, "action": "retire",
        "key": {"alg": key.alg().as_str(), "key_id": key.key_id()},
        "created_at": SEALED_AT,
        "note": "Synthetic test statement; these are public test keys."}),
    )
}

fn revoke_statement(key: &SealKey) -> String {
    pretty(
        &json!({"statement_version": KEY_STATEMENT_VERSION, "action": "revoke",
        "key": {"alg": key.alg().as_str(), "key_id": key.key_id()},
        "created_at": CREATED_AT, "reason": "superseded",
        "note": "Synthetic test statement; these are public test keys."}),
    )
}

fn seal_name(statement: &str, key: &SealKey) -> String {
    format!(
        "{}.{}.seal.json",
        statement.strip_suffix(".json").unwrap(),
        key.key_id()
    )
}

fn seal_statement(tree: &mut Tree, statement: &str, signer: &SealKey) {
    let name = statement.rsplit_once('/').unwrap().1;
    let sealed = seal(tree[statement].as_bytes(), signer, STATEMENT, name);
    tree.insert(seal_name(statement, signer), sealed);
}

/// `first` is a genesis key; `second` is added by a transition statement that both seal.
fn added_tree(first: &SealKey, second: &SealKey) -> Tree {
    let mut tree = Tree::new();
    tree.insert(
        "keyset.json".to_owned(),
        key_set(vec![
            key_entry("test-only-first", first, "genesis"),
            key_entry("test-only-second", second, TRANSITION),
        ]),
    );
    tree.insert(
        TRANSITION.to_owned(),
        add_statement("test-only-second", second),
    );
    seal_statement(&mut tree, TRANSITION, first);
    seal_statement(&mut tree, TRANSITION, second);
    tree
}

/// The added tree with `second` retired by a statement sealed by both keys.
fn retired_tree(first: &SealKey, second: &SealKey) -> Tree {
    let mut tree = added_tree(first, second);
    edit_keys(&mut tree, |keys| {
        keys[1]["status"] = json!("retired");
        keys[1]["status_changed_at"] = json!(SEALED_AT);
        keys[1]["retirement"] = json!(RETIREMENT);
    });
    tree.insert(RETIREMENT.to_owned(), retire_statement(second));
    seal_statement(&mut tree, RETIREMENT, first);
    seal_statement(&mut tree, RETIREMENT, second);
    tree
}

/// The added tree with `second` revoked by a statement it sealed itself.
fn revoked_tree(first: &SealKey, second: &SealKey) -> Tree {
    let mut tree = added_tree(first, second);
    edit_keys(&mut tree, |keys| {
        keys[1]["status"] = json!("revoked");
        keys[1]["status_changed_at"] = json!(SEALED_AT);
        keys[1]["revocation"] = json!(REVOCATION);
    });
    tree.insert(REVOCATION.to_owned(), revoke_statement(second));
    seal_statement(&mut tree, REVOCATION, second);
    tree
}

fn genesis_tree(keys: &[(&str, &SealKey)]) -> Tree {
    let entries = keys
        .iter()
        .map(|(label, key)| key_entry(label, key, "genesis"))
        .collect();
    Tree::from([("keyset.json".to_owned(), key_set(entries))])
}

fn edit_keys(tree: &mut Tree, edit: impl FnOnce(&mut Vec<Value>)) {
    let mut set: Value = serde_json::from_str(&tree["keyset.json"]).unwrap();
    edit(set["keys"].as_array_mut().unwrap());
    tree.insert("keyset.json".to_owned(), pretty(&set));
}

fn verify_tree(tree: &Tree) -> agentciv_archive::ReleaseKeySetReport {
    let load = |path: &str| tree.get(path).cloned();
    verify_release_key_set(&tree["keyset.json"], &load, &DefaultSealVerifier).unwrap()
}

fn tree_error(tree: &Tree, index: usize) -> String {
    let report = verify_tree(tree);
    assert!(!report.valid);
    report.keys[index].error.clone().unwrap()
}

fn mutated(text: &str, edit: impl FnOnce(&mut Map<String, Value>)) -> String {
    let mut value: Value = serde_json::from_str(text).unwrap();
    edit(value.as_object_mut().unwrap());
    pretty(&value)
}

// ---------------------------------------------------------------------------
// Vectors
// ---------------------------------------------------------------------------

fn seal_vector(id: &str, key_name: &str) -> Value {
    let key = key(key_name);
    let bytes = subject();
    let issued = issue_file_seal(
        bytes.as_bytes(),
        &key,
        &options(MANIFEST, SUBJECT_NAME, SEALED_AT),
    )
    .unwrap();
    let preimage = build_file_seal_preimage(
        MANIFEST,
        SUBJECT_NAME,
        bytes.len() as u64,
        &sha256(bytes.as_bytes()),
        key.alg(),
        key.key_id(),
        SEALED_AT,
    );
    assert_eq!(issued.report.preimage_sha256, sha256(preimage.as_bytes()));
    json!({"id": id, "key": format!("archive-seal-crypto-vectors.json keys.{key_name}"),
        "alg": key.alg().as_str(),
        "requires_feature": (key.alg() != SealAlgorithm::Ed25519).then_some(PQ),
        "purpose": MANIFEST.as_str(), "subject_name": SUBJECT_NAME, "sealed_at": SEALED_AT,
        "preimage_utf8": preimage, "preimage_sha256": issued.report.preimage_sha256,
        "file_sha256": issued.report.file_sha256, "file_utf8": issued.file})
}

fn key_set_vector(id: &str, description: &str, pq: bool, active: usize, tree: Tree) -> Value {
    json!({"id": id, "description": description, "requires_feature": pq.then_some(PQ),
        "expected": {"valid": true, "active_keys": active}, "files": tree})
}

fn generate() -> (Vec<Value>, Vec<Value>) {
    let (a, b) = (key("ed25519_a"), key("ed25519_b"));
    let mut seals = vec![
        seal_vector("ed25519-a-manifest", "ed25519_a"),
        seal_vector("ed25519-b-manifest", "ed25519_b"),
    ];
    let mut sets = vec![
        key_set_vector(
            "ed25519-genesis-adds-second",
            "A genesis key and a second key added by a transition statement that both keys sealed.",
            false,
            2,
            added_tree(&a, &b),
        ),
        key_set_vector(
            "ed25519-second-retired",
            "The same set after the second key was retired by a statement sealed by both keys.",
            false,
            1,
            retired_tree(&a, &b),
        ),
        key_set_vector(
            "ed25519-second-revoked",
            "The same set after the second key was revoked by a statement it sealed itself.",
            false,
            1,
            revoked_tree(&a, &b),
        ),
    ];
    if PQ_SEAL_ENABLED {
        let (hybrid, slh) = (key("composite_a"), key("slh_dsa_sha2_128s_a"));
        seals.push(seal_vector("hybrid-manifest", "composite_a"));
        seals.push(seal_vector("slh-dsa-manifest", "slh_dsa_sha2_128s_a"));
        sets.push(key_set_vector(
            "hybrid-and-slh-dsa-genesis",
            "Two genesis keys on different foundations: the RFC 10073 hybrid and SLH-DSA-SHA2-128s.",
            true,
            2,
            genesis_tree(&[("test-only-hybrid", &hybrid), ("test-only-slh-dsa", &slh)]),
        ));
        sets.push(key_set_vector(
            "hybrid-adds-slh-dsa",
            "A genesis hybrid key adds an SLH-DSA-SHA2-128s key by a transition statement both sealed.",
            true,
            2,
            added_tree(&hybrid, &slh),
        ));
    }
    (seals, sets)
}

fn available(value: &Value) -> bool {
    PQ_SEAL_ENABLED || value["requires_feature"].is_null()
}

fn filtered(values: &Value) -> Vec<Value> {
    values
        .as_array()
        .unwrap()
        .iter()
        .filter(|value| available(value))
        .cloned()
        .collect()
}

fn recorded() -> Value {
    serde_json::from_str(VECTORS).unwrap()
}

fn recorded_seal(id: &str) -> String {
    recorded()["seals"]
        .as_array()
        .unwrap()
        .iter()
        .find(|seal| seal["id"] == id)
        .unwrap()["file_utf8"]
        .as_str()
        .unwrap()
        .to_owned()
}

fn recorded_tree(id: &str) -> Tree {
    let sets = recorded();
    let set = sets["key_sets"]
        .as_array()
        .unwrap()
        .iter()
        .find(|set| set["id"] == id)
        .unwrap();
    serde_json::from_value(set["files"].clone()).unwrap()
}

/// Fixtures derived from the vectors: (path under the repository root, content).
fn fixtures(seals: &[Value], sets: &[Value]) -> Vec<(String, String)> {
    let seal = seals[0]["file_utf8"].as_str().unwrap();
    let keyset = sets[0]["files"]["keyset.json"].as_str().unwrap();
    let add = sets[0]["files"][TRANSITION].as_str().unwrap();
    let retire = sets[1]["files"][RETIREMENT].as_str().unwrap();
    let revoke = sets[2]["files"][REVOCATION].as_str().unwrap();
    let keys = |edit: &dyn Fn(&mut Value)| {
        let mut value: Value = serde_json::from_str(keyset).unwrap();
        edit(&mut value);
        pretty(&value)
    };
    let valid = "conformance/fixtures/valid";
    let invalid = "conformance/fixtures/invalid";
    let mut files = vec![
        (format!("{valid}/file-seal.json"), seal.to_owned()),
        (format!("{valid}/release-keys.json"), keyset.to_owned()),
        (
            format!("{valid}/release-key-statement.json"),
            add.to_owned(),
        ),
    ];
    let mut bad = |group: &str, name: &str, text: String| {
        files.push((format!("{invalid}/{group}/{name}.json"), text));
    };
    bad(
        "file-seal",
        "unexpected-field",
        mutated(seal, |seal| {
            seal.insert("time_anchor".into(), json!({}));
        }),
    );
    bad(
        "file-seal",
        "unknown-purpose",
        mutated(seal, |seal| seal["purpose"] = json!("agentciv-anything")),
    );
    bad(
        "file-seal",
        "archive-seal-preimage-version",
        mutated(seal, |seal| {
            seal["preimage_version"] = json!(PREIMAGE_VERSION)
        }),
    );
    bad(
        "file-seal",
        "subject-name-with-path",
        mutated(seal, |seal| seal["subject_name"] = json!("dist/SHA256SUMS")),
    );
    bad(
        "file-seal",
        "negative-subject-bytes",
        mutated(seal, |seal| seal["subject_bytes"] = json!(-1)),
    );
    bad(
        "file-seal",
        "hybrid-with-ed25519-lengths",
        mutated(seal, |seal| seal["alg"] = json!("ed25519+ml-dsa-65")),
    );
    bad(
        "release-keys",
        "no-release-key-state-with-keys",
        keys(&|set| set["state"] = json!("no_release_key")),
    );
    bad(
        "release-keys",
        "keys-published-without-keys",
        keys(&|set| set["keys"] = json!([])),
    );
    bad(
        "release-keys",
        "private-key-member",
        keys(&|set| set["keys"][0]["private_key_b64"] = json!("AAAA")),
    );
    bad(
        "release-keys",
        "active-key-with-retirement",
        keys(&|set| set["keys"][0]["retirement"] = json!(RETIREMENT)),
    );
    bad(
        "release-keys",
        "active-key-with-revocation",
        keys(&|set| set["keys"][0]["revocation"] = json!(REVOCATION)),
    );
    bad(
        "release-keys",
        "retirement-outside-the-directory",
        keys(&|set| {
            set["keys"][0]["status"] = json!("retired");
            set["keys"][0]["status_changed_at"] = json!(SEALED_AT);
            set["keys"][0]["retirement"] = json!("revocations/0002-retire.json");
        }),
    );
    bad(
        "release-keys",
        "retired-without-status-changed-at",
        keys(&|set| set["keys"][0]["status"] = json!("retired")),
    );
    bad(
        "release-keys",
        "introduced-by-outside-the-directory",
        keys(&|set| set["keys"][1]["introduced_by"] = json!("transitions/../../x.json")),
    );
    bad(
        "release-key-statement",
        "add-with-reason",
        mutated(add, |statement| {
            statement.insert("reason".into(), json!("superseded"));
        }),
    );
    bad(
        "release-key-statement",
        "add-without-public-key",
        mutated(add, |statement| {
            statement["key"]
                .as_object_mut()
                .unwrap()
                .remove("pubkey_b64");
        }),
    );
    bad(
        "release-key-statement",
        "retire-with-reason",
        mutated(retire, |statement| {
            statement.insert("reason".into(), json!("superseded"));
        }),
    );
    bad(
        "release-key-statement",
        "retire-with-public-key",
        mutated(retire, |statement| {
            statement["key"]["pubkey_b64"] = json!(encode_base64(key("ed25519_b").pubkey()));
        }),
    );
    bad(
        "release-key-statement",
        "revoke-without-reason",
        mutated(revoke, |statement| {
            statement.remove("reason");
        }),
    );
    bad(
        "release-key-statement",
        "private-key-member",
        mutated(revoke, |statement| {
            statement["key"]["private_key_b64"] = json!("AAAA");
        }),
    );
    files
}

#[test]
fn recorded_vectors_and_fixtures_regenerate_byte_for_byte_from_public_test_keys() {
    let (seals, sets) = generate();
    let mut file = recorded();
    let write = std::env::var_os("AGENTCIV_WRITE_FILE_SEAL_VECTORS").is_some();
    if write {
        if !PQ_SEAL_ENABLED {
            panic!("write vectors with --features pq-seal");
        }
        let bytes = subject();
        file["subject"] = json!({"name": SUBJECT_NAME, "utf8": bytes,
            "bytes": bytes.len(), "sha256": sha256(bytes.as_bytes())});
        file["seals"] = Value::Array(seals.clone());
        file["key_sets"] = Value::Array(sets.clone());
        fs::write(
            format!("{ROOT}/conformance/vectors/file-seal-vectors.json"),
            pretty(&file),
        )
        .unwrap();
    }
    assert_eq!(file["format"], FORMAT);
    assert_eq!(file["subject"]["utf8"], subject());
    assert_eq!(filtered(&file["seals"]), seals);
    assert_eq!(filtered(&file["key_sets"]), sets);
    assert_eq!(file["seals"].as_array().unwrap().len(), 4);
    assert_eq!(file["key_sets"].as_array().unwrap().len(), 5);
    for (path, text) in fixtures(&seals, &sets) {
        let path = format!("{ROOT}/{path}");
        if write {
            fs::create_dir_all(std::path::Path::new(&path).parent().unwrap()).unwrap();
            fs::write(&path, &text).unwrap();
        }
        let found = fs::read_to_string(&path).unwrap().replace("\r\n", "\n");
        assert_eq!(found, text, "{path}");
    }
}

#[test]
fn recorded_seals_verify_and_bind_the_exact_preimage() {
    let file = recorded();
    let bytes = subject();
    assert_eq!(file["subject"]["sha256"], sha256(bytes.as_bytes()));
    assert_eq!(file["subject"]["bytes"], bytes.len());
    for vector in filtered(&file["seals"]) {
        let text = vector["file_utf8"].as_str().unwrap();
        let seal = parse_file_seal(text).unwrap();
        assert_eq!(seal.file_seal_version, FILE_SEAL_VERSION);
        assert_eq!(seal.preimage_version, FILE_SEAL_PREIMAGE_VERSION);
        let report = verify_file_seal(
            bytes.as_bytes(),
            text,
            &manifest(),
            &[seal.key_id.as_str()],
            &DefaultSealVerifier,
        )
        .unwrap();
        assert!(report.verified && report.key_trusted);
        assert_eq!(report.sealed_at_basis, "signer_claimed");
        assert_eq!(report.build_provenance, "not_established_by_a_file_seal");
        assert_eq!(report.source_authenticity, "key_possession_verified_only");
        assert!(!report.authority_transferred);
        assert_eq!(report.file_sha256, sha256(text.as_bytes()));
        assert_eq!(report.preimage_sha256, vector["preimage_sha256"]);
        let expected = format!(
            "agentciv-file-seal-v1\nagentciv-release-manifest\nSHA256SUMS\n{}\n{}\n{}\n{}\n{SEALED_AT}\n",
            bytes.len(),
            sha256(bytes.as_bytes()),
            seal.alg.as_str(),
            seal.key_id
        );
        assert_eq!(vector["preimage_utf8"], expected);
    }
}

#[cfg(not(feature = "pq-seal"))]
#[test]
fn post_quantum_file_seals_are_unsupported_not_verified_without_the_feature() {
    for id in ["hybrid-manifest", "slh-dsa-manifest"] {
        let text = recorded_seal(id);
        let key_id = parse_file_seal(&text).unwrap().key_id;
        assert_eq!(
            verify_file_seal(
                subject().as_bytes(),
                &text,
                &manifest(),
                &[key_id.as_str()],
                &DefaultSealVerifier
            ),
            Err(FileSealError::Seal(SealError::UnsupportedAlgorithm))
        );
    }
    let report = verify_tree(&recorded_tree("hybrid-adds-slh-dsa"));
    assert!(!report.valid);
    assert_eq!(
        report.keys[1].error.as_deref(),
        Some("unsupported_algorithm")
    );
}

// ---------------------------------------------------------------------------
// Single file seals
// ---------------------------------------------------------------------------

#[test]
fn a_file_seal_signature_cannot_be_read_as_an_archive_seal_and_the_reverse() {
    let key = key("ed25519_a");
    let bytes = subject();
    let digest = sha256(bytes.as_bytes());
    let text = manifest_seal(&key);
    let parsed = parse_file_seal(&text).unwrap();
    let signature = decode_base64_canonical(&parsed.signature_b64).unwrap();
    let file_preimage = build_file_seal_preimage(
        MANIFEST,
        SUBJECT_NAME,
        bytes.len() as u64,
        &digest,
        key.alg(),
        key.key_id(),
        SEALED_AT,
    );
    // An archive seal preimage over the same digest, key, and time has a different first line.
    let archive_preimage =
        build_seal_preimage(&digest, &digest, key.alg(), key.key_id(), SEALED_AT);
    assert!(file_preimage.starts_with("agentciv-file-seal-v1\n"));
    assert!(archive_preimage.starts_with("agentciv-archive-seal-v1\n"));
    let verifier = DefaultSealVerifier;
    assert!(
        verifier
            .verify(
                key.alg(),
                key.pubkey(),
                file_preimage.as_bytes(),
                &signature
            )
            .is_ok()
    );
    assert_eq!(
        verifier.verify(
            key.alg(),
            key.pubkey(),
            archive_preimage.as_bytes(),
            &signature
        ),
        Err(SealError::CryptographicVerificationFailed)
    );
    let archive_signature = key
        .sign(
            archive_preimage.as_bytes(),
            MlDsaRandomness::ZeroForTestVectors,
        )
        .unwrap();
    let forged = mutated(&text, |seal| {
        seal["signature_b64"] = json!(encode_base64(&archive_signature));
    });
    assert_eq!(
        check_file_seal(bytes.as_bytes(), &forged, &manifest(), &verifier),
        Err(FileSealError::Seal(
            SealError::CryptographicVerificationFailed
        ))
    );
    // The same file sealed as a key statement is not a manifest seal, and relabelling it fails.
    let statement = seal(bytes.as_bytes(), &key, STATEMENT, SUBJECT_NAME);
    assert_eq!(
        check_file_seal(bytes.as_bytes(), &statement, &manifest(), &verifier),
        Err(FileSealError::PurposeMismatch)
    );
    let relabelled = mutated(&statement, |seal| {
        seal["purpose"] = json!(MANIFEST.as_str());
    });
    assert_eq!(
        check_file_seal(bytes.as_bytes(), &relabelled, &manifest(), &verifier),
        Err(FileSealError::Seal(
            SealError::CryptographicVerificationFailed
        ))
    );
}

fn check(bytes: &[u8], text: &str) -> Result<(), FileSealError> {
    check_file_seal(bytes, text, &manifest(), &DefaultSealVerifier).map(|_| ())
}

#[test]
fn every_changed_field_or_byte_is_refused_with_its_own_code() {
    let key = key("ed25519_a");
    let other = key_fn_b();
    let bytes = subject();
    let text = manifest_seal(&key);
    assert_eq!(check(bytes.as_bytes(), &text), Ok(()));
    let crypto = Err(FileSealError::Seal(
        SealError::CryptographicVerificationFailed,
    ));
    let schema = Err(FileSealError::InvalidFileSealSchema);

    let mut changed = bytes.clone().into_bytes();
    changed[0] ^= 1;
    assert_eq!(
        check(&changed, &text),
        Err(FileSealError::SubjectDigestMismatch)
    );
    let mut longer = bytes.clone();
    longer.push('\n');
    assert_eq!(
        check(longer.as_bytes(), &text),
        Err(FileSealError::SubjectLengthMismatch)
    );
    let edit = |field: &str, value: Value| {
        mutated(&text, |seal| {
            seal.insert(field.to_owned(), value);
        })
    };
    let cases: Vec<(String, Result<(), FileSealError>)> = vec![
        (
            edit("subject_name", json!("SHA256SUMS.txt")),
            Err(FileSealError::SubjectNameMismatch),
        ),
        (
            edit("subject_bytes", json!(bytes.len() + 1)),
            Err(FileSealError::SubjectLengthMismatch),
        ),
        (
            edit("subject_sha256", json!(sha256(b"other"))),
            Err(FileSealError::SubjectDigestMismatch),
        ),
        (
            edit("purpose", json!(STATEMENT.as_str())),
            Err(FileSealError::PurposeMismatch),
        ),
        (edit("sealed_at", json!("2026-12-03T00:00:00Z")), crypto),
        (
            edit("sealed_at", json!("2026-12-02T23:59:60Z")),
            Err(FileSealError::InvalidSealedAt),
        ),
        (edit("sealed_at", json!("2026-12-02 00:00:00")), schema),
        (
            edit("key_id", json!(other.key_id())),
            Err(FileSealError::Seal(SealError::KeyIdMismatch)),
        ),
        (
            edit("pubkey_b64", json!(encode_base64(other.pubkey()))),
            Err(FileSealError::Seal(SealError::KeyIdMismatch)),
        ),
        (
            edit("signature_b64", json!(encode_base64(&[7u8; 64]))),
            crypto,
        ),
        (
            edit(
                "signature_b64",
                json!(format!("{}{}", "A".repeat(85), "B==")),
            ),
            Err(FileSealError::Seal(SealError::InvalidBase64)),
        ),
        (
            edit("signature_b64", json!(encode_base64(&[7u8; 63]))),
            schema,
        ),
        (edit("alg", json!("ml-dsa-65")), schema),
        (
            edit("file_seal_version", json!("agentciv-file-seal/0.2")),
            schema,
        ),
        (edit("preimage_version", json!(PREIMAGE_VERSION)), schema),
        (edit("subject_bytes", json!("12")), schema),
        (edit("time_anchor", json!({})), schema),
        (
            edit("signer_note", json!("\u{00e9}".repeat(200))),
            Err(FileSealError::Seal(SealError::SignerNoteTooLarge)),
        ),
        (edit("signer_note", json!("x".repeat(257))), schema),
        (
            text.replacen("{", "{\n  \"alg\": \"ed25519\",", 1),
            Err(FileSealError::Seal(SealError::InvalidJson)),
        ),
        (
            "not json".to_owned(),
            Err(FileSealError::Seal(SealError::InvalidJson)),
        ),
        (
            format!("{text}{}", " ".repeat(MAX_SEAL_BYTES)),
            Err(FileSealError::Seal(SealError::SealTooLarge)),
        ),
    ];
    for (index, (changed, expected)) in cases.iter().enumerate() {
        assert_eq!(&check(bytes.as_bytes(), changed), expected, "case {index}");
    }
    // The unsigned note may change without breaking the seal.
    assert_eq!(
        check(
            bytes.as_bytes(),
            &edit("signer_note", json!("another note"))
        ),
        Ok(())
    );
}

fn key_fn_b() -> SealKey {
    key("ed25519_b")
}

#[test]
fn a_seal_is_accepted_only_for_a_key_the_verifier_pinned() {
    let (a, b) = (key("ed25519_a"), key("ed25519_b"));
    let bytes = subject();
    let text = manifest_seal(&a);
    let verify = |trusted: &[&str]| {
        verify_file_seal(
            bytes.as_bytes(),
            &text,
            &manifest(),
            trusted,
            &DefaultSealVerifier,
        )
        .map(|report| report.key_trusted)
    };
    assert_eq!(verify(&[]), Err(FileSealError::NoTrustedKey));
    assert_eq!(verify(&[b.key_id()]), Err(FileSealError::KeyNotTrusted));
    assert_eq!(verify(&[b.key_id(), a.key_id()]), Ok(true));
    let checked = check_file_seal(bytes.as_bytes(), &text, &manifest(), &DefaultSealVerifier);
    assert!(!checked.unwrap().key_trusted);
    assert_eq!(
        check(&vec![0u8; MAX_SUBJECT_BYTES + 1], &text),
        Err(FileSealError::SubjectTooLarge)
    );
}

#[test]
fn issuing_refuses_bad_names_times_notes_and_sizes() {
    let key = key("ed25519_a");
    let bytes = subject();
    let issue = |bytes: &[u8], name: &str, sealed_at: &str, note: Option<&str>| {
        let mut options = options(MANIFEST, name, sealed_at);
        options.signer_note = note;
        issue_file_seal(bytes, &key, &options).map(|issued| issued.file)
    };
    for name in [
        "",
        ".hidden",
        "-flag",
        "a/b",
        "a b",
        "a\nb",
        &"n".repeat(129),
    ] {
        assert_eq!(
            issue(bytes.as_bytes(), name, SEALED_AT, None),
            Err(FileSealError::InvalidSubjectName),
            "{name:?}"
        );
        assert!(!valid_subject_name(name));
    }
    assert!(valid_subject_name(&"n".repeat(MAX_SUBJECT_NAME_BYTES)));
    for sealed_at in [
        "2026-12-02",
        "2026-12-02T00:00:00+00:00",
        "2026-02-30T00:00:00Z",
    ] {
        assert_eq!(
            issue(bytes.as_bytes(), SUBJECT_NAME, sealed_at, None),
            Err(FileSealError::InvalidSealedAt)
        );
    }
    let long = "x".repeat(257);
    let error = issue(bytes.as_bytes(), SUBJECT_NAME, SEALED_AT, Some(&long)).unwrap_err();
    assert_eq!(error.code(), "signer_note_too_large");
    assert_eq!(
        issue(
            &vec![0u8; MAX_SUBJECT_BYTES + 1],
            SUBJECT_NAME,
            SEALED_AT,
            None
        ),
        Err(FileSealError::SubjectTooLarge)
    );
    // An empty file can be sealed, and a seal without a note omits the member.
    let empty = issue(b"", "EMPTY", SEALED_AT, None).unwrap();
    assert!(!empty.contains("signer_note"));
    let expectation = FileSealExpectation {
        purpose: MANIFEST,
        subject_name: "EMPTY",
    };
    assert!(check_file_seal(b"", &empty, &expectation, &DefaultSealVerifier).is_ok());
}

#[test]
fn purposes_and_error_codes_are_stable() {
    assert_eq!(
        FileSealPurpose::parse("agentciv-release-manifest"),
        Some(MANIFEST)
    );
    assert_eq!(
        FileSealPurpose::parse("agentciv-release-key-statement"),
        Some(STATEMENT)
    );
    assert_eq!(FileSealPurpose::parse("agentciv-archive-seal-v1"), None);
    let codes = [
        (FileSealError::SubjectTooLarge, "subject_too_large"),
        (FileSealError::InvalidSubjectName, "invalid_subject_name"),
        (FileSealError::UnknownPurpose, "unknown_purpose"),
        (
            FileSealError::InvalidFileSealSchema,
            "invalid_file_seal_schema",
        ),
        (FileSealError::PurposeMismatch, "purpose_mismatch"),
        (FileSealError::SubjectNameMismatch, "subject_name_mismatch"),
        (
            FileSealError::SubjectLengthMismatch,
            "subject_length_mismatch",
        ),
        (
            FileSealError::SubjectDigestMismatch,
            "subject_digest_mismatch",
        ),
        (FileSealError::InvalidSealedAt, "invalid_sealed_at"),
        (FileSealError::NoTrustedKey, "no_trusted_key"),
        (FileSealError::KeyNotTrusted, "key_not_trusted"),
        (
            FileSealError::SealedBeforeKeyNotBefore,
            "sealed_before_key_not_before",
        ),
        (
            FileSealError::InvalidReleaseKeySet,
            "invalid_release_key_set",
        ),
        (
            FileSealError::NoActiveReleaseKey,
            "release_key_set_has_no_active_key",
        ),
        (FileSealError::SealSetMemberCount, "seal_set_member_count"),
        (FileSealError::Seal(SealError::InvalidJson), "invalid_json"),
        (
            FileSealError::Issue(agentciv_archive::IssueError::SelfVerificationFailed),
            "self_verification_failed",
        ),
    ];
    for (error, code) in codes {
        assert_eq!(error.code(), code);
        assert_eq!(error.to_string(), code);
    }
}

// ---------------------------------------------------------------------------
// File seal sets
// ---------------------------------------------------------------------------

fn set_report(tree: &Tree, seals: &[&str]) -> agentciv_archive::FileSealSetReport {
    let keys = parse_release_key_set(&tree["keyset.json"]).unwrap();
    verify_file_seal_set(
        subject().as_bytes(),
        seals,
        &keys,
        &manifest(),
        &DefaultSealVerifier,
    )
    .unwrap()
}

#[test]
fn a_set_needs_a_valid_seal_from_every_active_key() {
    let (a, b) = (key("ed25519_a"), key("ed25519_b"));
    let tree = genesis_tree(&[("test-only-first", &a), ("test-only-second", &b)]);
    let (seal_a, seal_b) = (manifest_seal(&a), manifest_seal(&b));

    let report = set_report(&tree, &[&seal_b, &seal_a]);
    assert!(report.policy_satisfied && report.failures.is_empty());
    assert_eq!(report.required_keys[0].member, Some(1));
    assert_eq!(report.required_keys[1].member, Some(0));
    assert_eq!(report.subject_sha256, sha256(subject().as_bytes()));
    assert_eq!(
        report.verification_scope,
        "file_seal_set_all_active_release_keys"
    );
    assert_eq!(report.build_provenance, "not_established_by_a_file_seal");

    // Stripping one member leaves the set incomplete.
    let report = set_report(&tree, &[&seal_a]);
    assert!(!report.policy_satisfied);
    assert_eq!(report.failures, ["seal_set_incomplete"]);
    assert_eq!(report.required_keys[1].status, "missing");

    // A second copy of one key's seal does not stand in for the other key.
    let report = set_report(&tree, &[&seal_a, &seal_a]);
    assert_eq!(report.failures, ["seal_set_incomplete"]);

    // A damaged seal from a pinned key fails the set even when a good copy is present.
    let damaged = mutated(&seal_b, |seal| {
        seal["signature_b64"] = json!(encode_base64(&[9u8; 64]));
    });
    let report = set_report(&tree, &[&seal_a, &seal_b, &damaged]);
    assert_eq!(report.failures, ["seal_set_member_failed"]);
    assert_eq!(report.members[2].status, "failed");
    assert_eq!(
        report.members[2].error.as_deref(),
        Some("cryptographic_verification_failed")
    );
    let report = set_report(&tree, &[&seal_a, &damaged]);
    assert_eq!(
        report.failures,
        ["seal_set_member_failed", "seal_set_incomplete"]
    );

    // An unreadable member is treated as pinned and fails the set.
    let report = set_report(&tree, &[&seal_a, &seal_b, "{}"]);
    assert_eq!(report.failures, ["seal_set_member_failed"]);
    assert!(report.members[2].pinned && report.members[2].key_id.is_none());

    // A seal over another file, or under another purpose, does not count.
    let other = seal(b"other bytes", &b, MANIFEST, SUBJECT_NAME);
    let report = set_report(&tree, &[&seal_a, &other]);
    assert_eq!(
        report.members[1].error.as_deref(),
        Some("subject_length_mismatch")
    );
    let statement = seal(subject().as_bytes(), &b, STATEMENT, SUBJECT_NAME);
    let report = set_report(&tree, &[&seal_a, &statement]);
    assert_eq!(report.members[1].error.as_deref(), Some("purpose_mismatch"));
    assert!(!report.policy_satisfied);
}

#[test]
fn seals_from_keys_that_are_not_active_are_ignored_and_not_required() {
    let (a, b) = (key("ed25519_a"), key("ed25519_b"));
    let (seal_a, seal_b) = (manifest_seal(&a), manifest_seal(&b));
    let only_a = genesis_tree(&[("test-only-first", &a)]);

    // A valid seal from a key outside the set is reported, ignored, and never fatal.
    let report = set_report(&only_a, &[&seal_a, &seal_b]);
    assert!(report.policy_satisfied);
    assert_eq!(report.members[1].status, "unpinned_ignored");
    assert!(report.members[1].verified && !report.members[1].pinned);
    // It cannot satisfy the set on its own.
    let report = set_report(&only_a, &[&seal_b]);
    assert_eq!(report.failures, ["seal_set_incomplete"]);

    for status in ["retired", "revoked"] {
        let mut tree = genesis_tree(&[("test-only-first", &a), ("test-only-second", &b)]);
        edit_keys(&mut tree, |keys| {
            keys[1]["status"] = json!(status);
            keys[1]["status_changed_at"] = json!(SEALED_AT);
        });
        let report = set_report(&tree, &[&seal_a]);
        assert!(report.policy_satisfied, "{status}");
        assert_eq!(report.required_keys.len(), 1);
        let report = set_report(&tree, &[&seal_a, &seal_b]);
        assert_eq!(report.members[1].status, "unpinned_ignored");
        let report = set_report(&tree, &[&seal_b]);
        assert_eq!(report.failures, ["seal_set_incomplete"], "{status}");
    }
}

#[test]
fn a_set_refuses_seals_claimed_before_not_before_and_bad_member_counts() {
    let a = key("ed25519_a");
    let mut tree = genesis_tree(&[("test-only-first", &a)]);
    let seal_a = manifest_seal(&a);
    edit_keys(&mut tree, |keys| {
        keys[0]["not_before"] = json!("2026-12-02T00:00:01Z");
    });
    let report = set_report(&tree, &[&seal_a]);
    assert_eq!(
        report.failures,
        ["seal_set_member_failed", "seal_set_incomplete"]
    );
    assert_eq!(
        report.members[0].error.as_deref(),
        Some("sealed_before_key_not_before")
    );
    edit_keys(&mut tree, |keys| keys[0]["not_before"] = json!(SEALED_AT));
    assert!(set_report(&tree, &[&seal_a]).policy_satisfied);

    let keys = parse_release_key_set(&tree["keyset.json"]).unwrap();
    let run = |seals: &[&str], keys| {
        verify_file_seal_set(b"x", seals, keys, &manifest(), &DefaultSealVerifier).map(|_| ())
    };
    assert_eq!(run(&[], &keys), Err(FileSealError::SealSetMemberCount));
    let many = vec![seal_a.as_str(); MAX_SEAL_SET_MEMBERS + 1];
    assert_eq!(run(&many, &keys), Err(FileSealError::SealSetMemberCount));
    let empty = parse_release_key_set(&key_set(Vec::new())).unwrap();
    assert_eq!(
        run(&[&seal_a], &empty),
        Err(FileSealError::NoActiveReleaseKey)
    );
    edit_keys(&mut tree, |keys| {
        keys[0]["status"] = json!("retired");
        keys[0]["status_changed_at"] = json!(SEALED_AT);
    });
    let retired = parse_release_key_set(&tree["keyset.json"]).unwrap();
    assert_eq!(
        run(&[&seal_a], &retired),
        Err(FileSealError::NoActiveReleaseKey)
    );
}

#[cfg(feature = "pq-seal")]
#[test]
fn the_hybrid_and_slh_dsa_pair_is_all_of_not_any_of() {
    let tree = recorded_tree("hybrid-and-slh-dsa-genesis");
    let (hybrid, slh) = (
        recorded_seal("hybrid-manifest"),
        recorded_seal("slh-dsa-manifest"),
    );
    let report = set_report(&tree, &[&hybrid, &slh]);
    assert!(report.policy_satisfied);
    assert_eq!(report.required_keys[0].alg, SealAlgorithm::Ed25519MlDsa65);
    assert_eq!(report.required_keys[1].alg, SealAlgorithm::SlhDsaSha2_128s);
    for alone in [&hybrid, &slh] {
        assert_eq!(
            set_report(&tree, &[alone]).failures,
            ["seal_set_incomplete"]
        );
    }
    // Hedged seals from the same keys verify the same way.
    let key = key("slh_dsa_sha2_128s_a");
    let mut hedged = options(MANIFEST, SUBJECT_NAME, SEALED_AT);
    hedged.randomness = MlDsaRandomness::Hedged;
    let issued = issue_file_seal(subject().as_bytes(), &key, &hedged).unwrap();
    assert_ne!(issued.file, slh);
    assert!(set_report(&tree, &[&hybrid, &issued.file]).policy_satisfied);
}

// ---------------------------------------------------------------------------
// Release key set continuity
// ---------------------------------------------------------------------------

#[test]
fn recorded_key_sets_verify_and_report_how_each_key_was_introduced() {
    for set in filtered(&recorded()["key_sets"]) {
        let tree = recorded_tree(set["id"].as_str().unwrap());
        let report = verify_tree(&tree);
        assert!(report.valid, "{}", set["id"]);
        assert_eq!(report.active_keys, set["expected"]["active_keys"]);
        assert_eq!(
            report.bootstrap,
            "genesis_keys_are_trust_on_first_use_through_repository_history"
        );
        assert!(!report.authority_transferred);
        assert_eq!(report.keys[0].introduction, INTRODUCTION_GENESIS);
    }
    let added = verify_tree(&recorded_tree("ed25519-genesis-adds-second"));
    assert_eq!(added.keys[1].introduction, INTRODUCTION_VERIFIED);
    assert_eq!(
        added.keys[1].introducer_key_ids,
        [added.keys[0].key_id.clone()]
    );
    assert_eq!(added.keys[1].retirement, RETIREMENT_NOT_RETIRED);
    assert_eq!(added.keys[1].revocation, REVOCATION_NOT_REVOKED);
    assert_eq!(added.summary, "2 keys listed, 2 active");
    let retired = verify_tree(&recorded_tree("ed25519-second-retired"));
    assert_eq!(retired.keys[1].retirement, RETIREMENT_VERIFIED);
    assert_eq!(
        retired.keys[1].retirement_signer_key_ids,
        [
            retired.keys[1].key_id.clone(),
            retired.keys[0].key_id.clone()
        ]
    );
    let revoked = verify_tree(&recorded_tree("ed25519-second-revoked"));
    assert_eq!(revoked.keys[1].revocation, REVOCATION_VERIFIED);
    assert_eq!(
        revoked.keys[1].revocation_signer_key_ids,
        [revoked.keys[1].key_id.clone()]
    );
}

#[test]
fn the_empty_key_set_says_no_release_key_exists() {
    let tree = Tree::from([("keyset.json".to_owned(), key_set(Vec::new()))]);
    let report = verify_tree(&tree);
    assert!(report.valid);
    assert_eq!(report.state, "no_release_key");
    assert_eq!(report.summary, NO_RELEASE_KEY_SUMMARY);
    assert_eq!(report.active_keys, 0);
    assert!(report.keys.is_empty());
    // The directory shipped in the repository is in exactly this state.
    let shipped = fs::read_to_string(format!("{ROOT}/release/keys/keyset.json")).unwrap();
    let shipped = parse_release_key_set(&shipped).unwrap();
    assert!(shipped.keys.is_empty());
    assert_eq!(shipped.state, "no_release_key");
}

#[test]
fn a_key_cannot_be_added_without_seals_from_itself_and_an_existing_key() {
    let (a, b) = (key("ed25519_a"), key("ed25519_b"));
    let good = added_tree(&a, &b);
    assert!(verify_tree(&good).valid);
    let (by_a, by_b) = (seal_name(TRANSITION, &a), seal_name(TRANSITION, &b));

    let mut tree = good.clone();
    tree.remove(TRANSITION);
    assert_eq!(tree_error(&tree, 1), "transition_statement_missing");

    let mut tree = good.clone();
    tree.remove(&by_a);
    assert_eq!(
        tree_error(&tree, 1),
        "transition_not_sealed_by_an_existing_key"
    );

    let mut tree = good.clone();
    tree.remove(&by_b);
    assert_eq!(tree_error(&tree, 1), "transition_self_seal_missing");

    // The new key's seal under the existing key's file name is not the existing key's seal.
    let mut tree = good.clone();
    tree.insert(by_a.clone(), good[&by_b].clone());
    assert_eq!(tree_error(&tree, 1), "key_not_trusted");

    // A statement changed after sealing no longer matches its seals.
    let mut tree = good.clone();
    tree.insert(
        TRANSITION.to_owned(),
        good[TRANSITION].replace("Synthetic test statement", "Synthetic TEST statement"),
    );
    assert_eq!(tree_error(&tree, 1), "subject_digest_mismatch");

    // A statement for a different key, name, or start time does not introduce this key.
    for (field, value) in [
        ("name", json!("test-only-other")),
        ("not_before", json!("2026-12-01T00:00:01Z")),
        ("key_id", json!(a.key_id())),
        ("pubkey_b64", json!(encode_base64(a.pubkey()))),
    ] {
        let mut tree = good.clone();
        let changed = mutated(&good[TRANSITION], |statement| {
            statement["key"][field] = value
        });
        tree.insert(TRANSITION.to_owned(), changed);
        assert_eq!(
            tree_error(&tree, 1),
            "transition_statement_mismatch",
            "{field}"
        );
    }
    let mut tree = good.clone();
    let mut hybrid: Value = serde_json::from_str(&good[TRANSITION]).unwrap();
    hybrid["key"]["alg"] = json!("slh-dsa-sha2-128s");
    tree.insert(TRANSITION.to_owned(), pretty(&hybrid));
    assert_eq!(tree_error(&tree, 1), "transition_statement_mismatch");

    // A revoke statement, a malformed statement, or an oversized one is not an add statement.
    for text in [
        revoke_statement(&b),
        "{}".to_owned(),
        "not json".to_owned(),
        mutated(&good[TRANSITION], |s| {
            s["created_at"] = json!("2026-12-01T23:59:60Z")
        }),
        format!("{}{}", good[TRANSITION], " ".repeat(16 * 1024)),
    ] {
        let mut tree = good.clone();
        tree.insert(TRANSITION.to_owned(), text);
        assert_eq!(tree_error(&tree, 1), "key_statement_invalid");
    }

    // A seal with the manifest purpose over the statement does not count.
    let mut tree = good.clone();
    let name = TRANSITION.rsplit_once('/').unwrap().1;
    tree.insert(
        by_a.clone(),
        seal(good[TRANSITION].as_bytes(), &a, MANIFEST, name),
    );
    assert_eq!(tree_error(&tree, 1), "purpose_mismatch");

    // A revoked key cannot introduce a key, even with a valid seal.
    let mut tree = good.clone();
    edit_keys(&mut tree, |keys| {
        keys[0]["status"] = json!("revoked");
        keys[0]["status_changed_at"] = json!(SEALED_AT);
    });
    let report = verify_tree(&tree);
    assert_eq!(report.keys[0].revocation, REVOCATION_WITHOUT_STATEMENT);
    assert_eq!(report.keys[1].introduction, CHECK_FAILED);
    assert_eq!(
        report.keys[1].error.as_deref(),
        Some("transition_not_sealed_by_an_existing_key")
    );
    // A retired key still can.
    edit_keys(&mut tree, |keys| keys[0]["status"] = json!("retired"));
    assert!(verify_tree(&tree).valid);
}

#[test]
fn a_published_retirement_statement_must_match_and_be_self_sealed() {
    let (a, b) = (key("ed25519_a"), key("ed25519_b"));
    let good = retired_tree(&a, &b);
    let report = verify_tree(&good);
    assert!(report.valid);
    assert_eq!(report.keys[1].retirement, RETIREMENT_VERIFIED);
    assert_eq!(
        report.keys[1].retirement_signer_key_ids,
        [b.key_id(), a.key_id()]
    );
    let by_a = seal_name(RETIREMENT, &a);
    let by_b = seal_name(RETIREMENT, &b);

    let mut tree = good.clone();
    tree.remove(RETIREMENT);
    assert_eq!(tree_error(&tree, 1), "retirement_statement_missing");

    // A retirement sealed only by another key (without the retired key itself) is refused.
    let mut tree = good.clone();
    tree.remove(&by_b);
    assert_eq!(tree_error(&tree, 1), "retirement_self_seal_missing");

    // A retirement sealed only by the retired key itself verifies.
    let mut tree = good.clone();
    tree.remove(&by_a);
    let report = verify_tree(&tree);
    assert!(report.valid);
    assert_eq!(report.keys[1].retirement_signer_key_ids, [b.key_id()]);

    // Mismatched key_id or status_changed_at fails.
    let mut tree = good.clone();
    tree.insert(RETIREMENT.to_owned(), retire_statement(&a));
    assert_eq!(tree_error(&tree, 1), "retirement_statement_mismatch");

    let mut tree = good.clone();
    edit_keys(&mut tree, |keys| {
        keys[1]["status_changed_at"] = json!("2026-12-03T00:00:00Z");
    });
    assert_eq!(tree_error(&tree, 1), "retirement_statement_mismatch");

    // Wrong action fails as invalid statement.
    let mut tree = good.clone();
    tree.insert(RETIREMENT.to_owned(), revoke_statement(&b));
    assert_eq!(tree_error(&tree, 1), "key_statement_invalid");

    // Damaged self-seal or damaged cosigner seal fails.
    let mut tree = good.clone();
    let damaged = mutated(&good[&by_b], |seal| {
        seal["signature_b64"] = json!(encode_base64(&[3u8; 64]));
    });
    tree.insert(by_b, damaged);
    assert_eq!(tree_error(&tree, 1), "cryptographic_verification_failed");

    let mut tree = good.clone();
    let damaged = mutated(&good[&by_a], |seal| {
        seal["signature_b64"] = json!(encode_base64(&[5u8; 64]));
    });
    tree.insert(by_a, damaged);
    assert_eq!(tree_error(&tree, 1), "cryptographic_verification_failed");

    // Standalone retired key without a statement reports retired_without_statement.
    let mut tree = good.clone();
    edit_keys(&mut tree, |keys| {
        keys[1].as_object_mut().unwrap().remove("retirement");
    });
    let report = verify_tree(&tree);
    assert!(report.valid);
    assert_eq!(report.keys[1].retirement, RETIREMENT_WITHOUT_STATEMENT);

    // A retired key later revoked keeps its verified retirement even when status_changed_at moves.
    let mut tree = good.clone();
    edit_keys(&mut tree, |keys| {
        keys[1]["status"] = json!("revoked");
        keys[1]["status_changed_at"] = json!("2026-12-05T00:00:00Z");
        keys[1]["revocation"] = json!(REVOCATION);
    });
    tree.insert(REVOCATION.to_owned(), revoke_statement(&b));
    seal_statement(&mut tree, REVOCATION, &b);
    let report = verify_tree(&tree);
    assert!(report.valid);
    assert_eq!(report.keys[1].retirement, RETIREMENT_VERIFIED);
    assert_eq!(report.keys[1].revocation, REVOCATION_VERIFIED);

    // Reusing a transition path as a retirement path is malformed.
    let mut tree = good.clone();
    edit_keys(&mut tree, |keys| {
        keys[1]["retirement"] = json!(TRANSITION);
    });
    assert_eq!(
        parse_release_key_set(&tree["keyset.json"]),
        Err(FileSealError::InvalidReleaseKeySet)
    );
}

#[test]
fn a_published_revocation_statement_must_match_and_be_sealed() {
    let (a, b) = (key("ed25519_a"), key("ed25519_b"));
    let good = revoked_tree(&a, &b);
    assert!(verify_tree(&good).valid);
    let by_b = seal_name(REVOCATION, &b);

    let mut tree = good.clone();
    tree.remove(REVOCATION);
    assert_eq!(tree_error(&tree, 1), "revocation_statement_missing");

    let mut tree = good.clone();
    tree.remove(&by_b);
    assert_eq!(tree_error(&tree, 1), "revocation_statement_not_sealed");
    // Another key in the set that is not revoked may seal it instead.
    seal_statement(&mut tree, REVOCATION, &a);
    assert!(verify_tree(&tree).valid);

    let mut tree = good.clone();
    tree.insert(REVOCATION.to_owned(), revoke_statement(&a));
    assert_eq!(tree_error(&tree, 1), "revocation_statement_mismatch");

    let mut tree = good.clone();
    tree.insert(REVOCATION.to_owned(), add_statement("test-only-second", &b));
    assert_eq!(tree_error(&tree, 1), "key_statement_invalid");

    let mut tree = good.clone();
    let damaged = mutated(&good[&by_b], |seal| {
        seal["signature_b64"] = json!(encode_base64(&[3u8; 64]));
    });
    tree.insert(by_b, damaged);
    assert_eq!(tree_error(&tree, 1), "cryptographic_verification_failed");
}

#[test]
fn malformed_key_sets_are_refused() {
    let (a, b) = (key("ed25519_a"), key("ed25519_b"));
    let good = added_tree(&a, &b)["keyset.json"].clone();
    assert!(parse_release_key_set(&good).is_ok());
    let edit = |change: &dyn Fn(&mut Value)| {
        let mut set: Value = serde_json::from_str(&good).unwrap();
        change(&mut set);
        pretty(&set)
    };
    let cases = [
        "not json".to_owned(),
        good.replacen("{", "{\n  \"state\": \"keys_published\",", 1),
        format!("{good}{}", " ".repeat(MAX_RELEASE_KEY_SET_BYTES)),
        edit(&|set| set["keyset_version"] = json!("agentciv-release-keys/0.2")),
        edit(&|set| set["state"] = json!("no_release_key")),
        edit(&|set| set["keys"] = json!([])),
        edit(&|set| set["keys"][1]["name"] = json!("test-only-first")),
        edit(&|set| set["keys"][1] = set["keys"][0].clone()),
        edit(&|set| set["keys"][0]["key_id"] = json!(sha256(b"other"))),
        edit(&|set| set["keys"][0]["pubkey_b64"] = set["keys"][1]["pubkey_b64"].clone()),
        edit(&|set| set["keys"][0]["pubkey_b64"] = json!(format!("{}B=", "A".repeat(42)))),
        edit(&|set| set["keys"][0]["not_before"] = json!("2026-12-01T23:59:60Z")),
        edit(&|set| set["keys"][0]["introduced_by"] = json!(TRANSITION)),
        edit(&|set| set["keys"].as_array_mut().unwrap().reverse()),
        edit(&|set| set["keys"][0]["private_key_b64"] = json!("AAAA")),
        edit(&|set| {
            set["keys"][0]["status"] = json!("retired");
            set["keys"][0]["status_changed_at"] = json!("2026-12-01T23:59:60Z");
        }),
        edit(&|set| {
            let third = SealKey::from_private_key(
                SealAlgorithm::Ed25519,
                &Sha256::digest(b"agentciv-file-seal-vectors third test key"),
                CREATED_AT,
            )
            .unwrap();
            let third = key_entry("test-only-third", &third, TRANSITION);
            set["keys"].as_array_mut().unwrap().push(third);
        }),
    ];
    for (index, text) in cases.iter().enumerate() {
        assert_eq!(
            parse_release_key_set(text),
            Err(FileSealError::InvalidReleaseKeySet),
            "case {index}"
        );
    }
    let load = |_: &str| None;
    assert_eq!(
        verify_release_key_set("{}", &load, &DefaultSealVerifier).map(|_| ()),
        Err(FileSealError::InvalidReleaseKeySet)
    );
}
