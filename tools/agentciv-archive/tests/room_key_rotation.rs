//! Room key rotation vectors: deterministic generation from fixed seeds, recorded conformance
//! vectors, schema fixtures, failure paths, the signing library, and both commands.
//!
//! Regenerate `conformance/vectors/room-key-rotation-vectors.json` and
//! `conformance/fixtures/valid/room-key-rotations.json` with
//! `AGENTCIV_WRITE_ROOM_KEY_ROTATION_VECTORS=1 cargo test -p agentciv-archive --features pq-seal
//! --test room_key_rotation`.

use agentciv_archive::issue::files::write_new;
use agentciv_archive::issue::{MlDsaRandomness, SealKey};
use agentciv_archive::peer_list::PeerListSignature;
use agentciv_archive::room_key_rotation::{
    MAX_ROTATIONS_BYTES, ROTATION_PREIMAGE_VERSION, ROTATIONS_CONTENT_TRUST, ROTATIONS_VERSION,
    RoomKeyRotation, RoomKeyRotations, RotationError, RotationOptions, RotationReport,
    build_rotation_preimage, parse_room_key_rotations, rotation_content_sha256,
    verify_room_key_rotations, verify_room_key_rotations_bytes,
    verify_room_key_rotations_with_default_verifier,
};
use agentciv_archive::room_key_rotation_issue::{
    RotationIssueError, SignRotationOptions, sign_room_key_rotation,
};
use agentciv_archive::timestamp::parse_utc_seconds;
use agentciv_archive::{
    DefaultSealVerifier, PQ_SEAL_ENABLED, SealAlgorithm, SealError, encode_base64,
};
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const VECTORS_PATH: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../conformance/vectors/room-key-rotation-vectors.json"
);
const FIXTURE_PATH: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../conformance/fixtures/valid/room-key-rotations.json"
);
const INVALID_DIR: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../conformance/fixtures/invalid/room-key-rotations"
);
const VECTORS: &str = include_str!("../../../conformance/vectors/room-key-rotation-vectors.json");
const FORMAT: &str = "agentciv-room-key-rotation-vectors/0.1";
const CREATED_AT: &str = "2026-11-01T00:00:00Z";
const FIRST: &str = "2026-12-01T00:00:00Z";
const SECOND: &str = "2026-12-02T00:00:00Z";
const NOW: &str = "2026-12-03T00:00:00Z";
const WORLD: &str = "civ:example-commons.01";
const ORIGIN: &str = "https://commons.example.org";
const PQ: &str = "pq-seal";

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn sha256_hex(bytes: &[u8]) -> String {
    hex(&Sha256::digest(bytes))
}

fn seed(name: &str, part: &str) -> ([u8; 32], String) {
    let label = format!("{FORMAT} {name} {part}");
    (Sha256::digest(label.as_bytes()).into(), label)
}

fn now() -> i64 {
    parse_utc_seconds(NOW).unwrap()
}

/// A public test key derived from fixed labels, and its description for the vector file.
fn ed25519_key(name: &str, keys: &mut Map<String, Value>) -> SealKey {
    let (secret, label) = seed(name, "ed25519 secret");
    let key = SealKey::from_private_key(SealAlgorithm::Ed25519, &secret, CREATED_AT).unwrap();
    keys.insert(
        name.to_owned(),
        json!({"alg": "ed25519", "requires_feature": null, "key_id": key.key_id(),
            "pubkey_b64": encode_base64(key.pubkey()),
            "derivation": format!("ed25519_secret = SHA-256(ASCII {label:?})"),
            "ed25519_secret_hex": hex(&secret)}),
    );
    key
}

#[cfg(feature = "pq-seal")]
fn composite_key(name: &str, keys: &mut Map<String, Value>) -> SealKey {
    let (mldsa, mldsa_label) = seed(name, "ml-dsa-65 seed");
    let (secret, ed_label) = seed(name, "ed25519 secret");
    let mut private = mldsa.to_vec();
    private.extend(secret);
    let key =
        SealKey::from_private_key(SealAlgorithm::Ed25519MlDsa65, &private, CREATED_AT).unwrap();
    keys.insert(
        name.to_owned(),
        json!({"alg": "ed25519+ml-dsa-65", "requires_feature": PQ, "key_id": key.key_id(),
            "pubkey_b64": encode_base64(key.pubkey()),
            "derivation": format!("ml_dsa_65_seed_xi = SHA-256(ASCII {mldsa_label:?}); ed25519_secret = SHA-256(ASCII {ed_label:?}); public key = ML-DSA-65 public key (1952 B) || Ed25519 public key (32 B)"),
            "ml_dsa_65_seed_hex": hex(&mldsa), "ed25519_secret_hex": hex(&secret)}),
    );
    key
}

fn ids(keys: &[&SealKey]) -> Vec<String> {
    keys.iter().map(|key| key.key_id().to_owned()).collect()
}

fn statement(
    sequence: u64,
    issued_at: &str,
    from: &[&SealKey],
    to: &[&SealKey],
) -> RoomKeyRotation {
    RoomKeyRotation {
        sequence,
        issued_at: issued_at.to_owned(),
        previous_key_ids: ids(from),
        next_key_ids: ids(to),
        signatures: Vec::new(),
    }
}

fn document(rotations: Vec<RoomKeyRotation>) -> RoomKeyRotations {
    RoomKeyRotations {
        rotations_version: ROTATIONS_VERSION.to_owned(),
        content_trust: ROTATIONS_CONTENT_TRUST.to_owned(),
        outside_systems: "not_granted".to_owned(),
        world_id: WORLD.to_owned(),
        origin: ORIGIN.to_owned(),
        rotations,
    }
}

/// Sign statement `index` of `document` with `keys`, in order, over the contract's preimage.
/// Test-only and independent of `sign_room_key_rotation`, so it can also make documents that
/// the signing command refuses.
fn sign(document: &mut RoomKeyRotations, index: usize, keys: &[&SealKey]) {
    let signatures: Vec<PeerListSignature> = keys
        .iter()
        .map(|key| {
            let preimage = build_rotation_preimage(
                document,
                &document.rotations[index],
                key.alg(),
                key.key_id(),
            );
            PeerListSignature {
                alg: key.alg(),
                key_id: key.key_id().to_owned(),
                pubkey_b64: encode_base64(key.pubkey()),
                signature_b64: encode_base64(
                    &key.sign(preimage.as_bytes(), MlDsaRandomness::ZeroForTestVectors)
                        .unwrap(),
                ),
            }
        })
        .collect();
    document.rotations[index].signatures = signatures;
}

/// Sign every statement with its full required signer set.
fn sign_all(mut document: RoomKeyRotations, keys: &[&SealKey]) -> RoomKeyRotations {
    for index in 0..document.rotations.len() {
        let required = document.rotations[index].required_signers();
        let signers: Vec<&SealKey> = required
            .iter()
            .map(|id| *keys.iter().find(|key| key.key_id() == id).unwrap())
            .collect();
        sign(&mut document, index, &signers);
    }
    document
}

fn text(document: &RoomKeyRotations) -> String {
    serde_json::to_string_pretty(document).unwrap()
}

fn flip_signature_byte(document: &mut RoomKeyRotations, index: usize, byte: usize) {
    let signature = &mut document.rotations[index].signatures[0];
    let mut bytes = agentciv_archive::decode_base64_canonical(&signature.signature_b64).unwrap();
    bytes[byte] ^= 0x01;
    signature.signature_b64 = encode_base64(&bytes);
}

struct Case {
    id: &'static str,
    description: &'static str,
    requires_pq: bool,
    json: String,
    suffix_spaces: usize,
    now: &'static str,
    trusted: Vec<String>,
    current: Option<Vec<String>>,
    previous: Option<&'static str>,
    expect_origin: Option<&'static str>,
    expect_world_id: Option<&'static str>,
    expected: Result<Option<u64>, &'static str>,
}

impl Case {
    fn new(id: &'static str, description: &'static str, document: &RoomKeyRotations) -> Self {
        Self::raw(id, description, text(document), document)
    }

    fn raw(
        id: &'static str,
        description: &'static str,
        json: String,
        document: &RoomKeyRotations,
    ) -> Self {
        Self {
            id,
            description,
            requires_pq: document
                .rotations
                .iter()
                .flat_map(|rotation| &rotation.signatures)
                .any(|sig| sig.alg != SealAlgorithm::Ed25519),
            json,
            suffix_spaces: 0,
            now: NOW,
            trusted: Vec::new(),
            current: None,
            previous: None,
            expect_origin: None,
            expect_world_id: None,
            expected: Ok(None),
        }
    }

    fn pinned(mut self, trusted: &[&SealKey], anchor: u64) -> Self {
        self.trusted = ids(trusted);
        self.expected = Ok(Some(anchor));
        self
    }

    fn fails(mut self, code: &'static str) -> Self {
        self.expected = Err(code);
        self
    }

    fn value(&self) -> Value {
        let requires = if self.requires_pq {
            Value::from(PQ)
        } else {
            Value::Null
        };
        let expected = match self.expected {
            Ok(anchor) => {
                let document = parse_room_key_rotations(&self.json).unwrap();
                let statements: Vec<Value> = document
                    .rotations
                    .iter()
                    .map(|rotation| {
                        let signed: Vec<Value> = rotation
                            .signatures
                            .iter()
                            .map(|sig| {
                                let preimage = build_rotation_preimage(
                                    &document,
                                    rotation,
                                    sig.alg,
                                    &sig.key_id,
                                );
                                json!({"alg": sig.alg.as_str(), "key_id": sig.key_id,
                                    "preimage_utf8": preimage,
                                    "preimage_sha256": sha256_hex(preimage.as_bytes())})
                            })
                            .collect();
                        json!({"sequence": rotation.sequence,
                            "content_sha256": rotation_content_sha256(&document, rotation),
                            "signed_preimages": signed})
                    })
                    .collect();
                let head = document.rotations.last().unwrap();
                json!({"valid": true, "head_key_ids": head.next_key_ids,
                    "last_sequence": head.sequence, "anchor_sequence": anchor,
                    "statements": statements})
            }
            Err(code) => json!({"valid": false, "error": code}),
        };
        json!({
            "id": self.id,
            "description": self.description,
            "requires_feature": requires,
            "document_json": self.json,
            "document_json_suffix_spaces": self.suffix_spaces,
            "options": {
                "now": self.now,
                "trusted_key_ids": self.trusted,
                "current_key_ids": self.current,
                "previous_case": self.previous,
                "expect_origin": self.expect_origin,
                "expect_world_id": self.expect_world_id,
            },
            "expected": expected,
        })
    }
}

struct Generated {
    keys: Map<String, Value>,
    cases: Vec<Value>,
}

#[allow(clippy::too_many_lines)]
fn generate() -> Generated {
    let mut keys = Map::new();
    let mut cases: Vec<Case> = Vec::new();
    let e1 = ed25519_key("key_e1", &mut keys);
    let e2 = ed25519_key("key_e2", &mut keys);
    let e3 = ed25519_key("key_e3", &mut keys);
    let e4 = ed25519_key("key_e4", &mut keys);
    let all = [&e1, &e2, &e3, &e4];

    let chain = sign_all(
        document(vec![
            statement(1, FIRST, &[&e1], &[&e2]),
            statement(2, SECOND, &[&e2], &[&e3]),
        ]),
        &all,
    );
    let mut case = Case::new(
        "valid-ed25519-chain",
        "e1 to e2, then e2 to e3; a reader that pinned e1 moves its pin to e3",
        &chain,
    )
    .pinned(&[&e1], 0);
    case.current = Some(ids(&[&e3]));
    case.expect_origin = Some(ORIGIN);
    case.expect_world_id = Some(WORLD);
    cases.push(case);
    cases.push(Case::new(
        "valid-unpinned",
        "no pin supplied: the chain is consistent, which says nothing about who holds the keys",
        &chain,
    ));
    cases.push(
        Case::new(
            "valid-pinned-middle",
            "a pin on e2 anchors after sequence 1",
            &chain,
        )
        .pinned(&[&e2], 1),
    );
    cases.push(
        Case::new(
            "valid-pinned-head",
            "a pin on e3 is already current",
            &chain,
        )
        .pinned(&[&e3], 2),
    );

    let first = sign_all(document(vec![statement(1, FIRST, &[&e1], &[&e2])]), &all);
    cases.push(
        Case::new("valid-first-rotation", "one statement, e1 to e2", &first).pinned(&[&e1], 0),
    );
    let mut case = Case::new(
        "valid-extends-accepted",
        "the two-statement chain offered after the caller accepted the first statement alone",
        &chain,
    )
    .pinned(&[&e2], 1);
    case.previous = Some("valid-first-rotation");
    cases.push(case);

    let pruned = sign_all(document(vec![statement(2, SECOND, &[&e2], &[&e3])]), &all);
    let mut case = Case::new(
        "valid-pruned-chain",
        "the operator dropped statement 1; a pin on e2 still chains",
        &pruned,
    )
    .pinned(&[&e2], 1);
    case.previous = Some("valid-ed25519-chain");
    cases.push(case);
    let mut case = Case::new(
        "pruned-chain-old-pin",
        "statement 1 was dropped, so a reader that pinned only e1 cannot move by verification",
        &pruned,
    )
    .fails("untrusted_signer");
    case.trusted = ids(&[&e1]);
    cases.push(case);
    let mut case = Case::new(
        "untrusted-signer",
        "no pinned key appears in the chain",
        &chain,
    )
    .fails("untrusted_signer");
    case.trusted = ids(&[&e4]);
    cases.push(case);

    let mut case = Case::new(
        "head-mismatch",
        "the room's current keys are e2, but the newest statement moves to e3",
        &chain,
    )
    .fails("rotation_head_mismatch");
    case.current = Some(ids(&[&e2]));
    cases.push(case);

    let mut only_old = document(vec![statement(1, FIRST, &[&e1], &[&e2])]);
    sign(&mut only_old, 0, &[&e1]);
    cases.push(
        Case::new(
            "missing-new-key-signature",
            "only the old key signed: the new key never proved possession",
            &only_old,
        )
        .fails("missing_rotation_signature"),
    );
    let mut only_new = document(vec![statement(1, FIRST, &[&e1], &[&e2])]);
    sign(&mut only_new, 0, &[&e2]);
    cases.push(
        Case::new(
            "missing-old-key-signature",
            "only the new key signed: a key cannot endorse itself",
            &only_new,
        )
        .fails("missing_rotation_signature"),
    );
    let mut extra = document(vec![statement(1, FIRST, &[&e1], &[&e2])]);
    sign(&mut extra, 0, &[&e1, &e2, &e3]);
    cases.push(
        Case::new(
            "unexpected-signer",
            "a third key signed beside both sets",
            &extra,
        )
        .fails("unexpected_signer"),
    );
    let mut twice = first.clone();
    let repeated = twice.rotations[0].signatures[0].clone();
    twice.rotations[0].signatures.push(repeated);
    cases.push(
        Case::new(
            "duplicate-signer",
            "the old key's signature appears twice",
            &twice,
        )
        .fails("duplicate_signer"),
    );

    let mut flipped = chain.clone();
    flip_signature_byte(&mut flipped, 1, 0);
    cases.push(
        Case::new(
            "signature-bit-flip",
            "bit 0 of statement 2's first signature flipped",
            &flipped,
        )
        .fails("cryptographic_verification_failed"),
    );
    let mut redated = chain.clone();
    redated.rotations[1].issued_at = "2026-12-02T00:00:01Z".to_owned();
    cases.push(
        Case::new(
            "statement-tampered",
            "statement 2's issued_at changed after signing",
            &redated,
        )
        .fails("cryptographic_verification_failed"),
    );
    let mut other_world = chain.clone();
    other_world.world_id = "civ:another-room.01".to_owned();
    cases.push(
        Case::new(
            "cross-world-replay",
            "the signed statements copied under another world id",
            &other_world,
        )
        .fails("cryptographic_verification_failed"),
    );
    let mut other_origin = chain.clone();
    other_origin.origin = "https://elsewhere.example.org".to_owned();
    cases.push(
        Case::new(
            "cross-origin-replay",
            "the signed statements copied under another origin",
            &other_origin,
        )
        .fails("cryptographic_verification_failed"),
    );
    let mut case = Case::new(
        "wrong-expected-world",
        "the caller expected another world id",
        &chain,
    )
    .fails("publisher_world_mismatch");
    case.expect_world_id = Some("civ:another-room.01");
    cases.push(case);
    let mut case = Case::new(
        "wrong-expected-origin",
        "the caller fetched the document from another origin",
        &chain,
    )
    .fails("publisher_mismatch");
    case.expect_origin = Some("https://elsewhere.example.org");
    cases.push(case);
    let mut wrong_id = first.clone();
    wrong_id.rotations[0].signatures[0].key_id = e3.key_id().to_owned();
    wrong_id.rotations[0].previous_key_ids = ids(&[&e3]);
    cases.push(
        Case::new(
            "key-id-mismatch",
            "key_id does not derive from pubkey_b64",
            &wrong_id,
        )
        .fails("key_id_mismatch"),
    );

    let mut case = Case::new(
        "rollback",
        "the first statement alone offered after the caller accepted the two-statement chain",
        &first,
    )
    .fails("rotation_rollback");
    case.previous = Some("valid-ed25519-chain");
    cases.push(case);
    let fork = sign_all(document(vec![statement(1, FIRST, &[&e1], &[&e4])]), &all);
    let mut case = Case::new(
        "forked-sequence",
        "a validly signed sequence 1 to e4 after the caller accepted sequence 1 to e2",
        &fork,
    )
    .fails("rotation_sequence_reused");
    case.previous = Some("valid-first-rotation");
    cases.push(case);

    let gap = sign_all(
        document(vec![
            statement(1, FIRST, &[&e1], &[&e2]),
            statement(3, SECOND, &[&e2], &[&e3]),
        ]),
        &all,
    );
    cases.push(
        Case::new("sequence-gap", "sequence 2 is missing", &gap).fails("rotation_sequence_gap"),
    );
    let backwards = sign_all(
        document(vec![
            statement(1, SECOND, &[&e1], &[&e2]),
            statement(2, FIRST, &[&e2], &[&e3]),
        ]),
        &all,
    );
    cases.push(
        Case::new(
            "out-of-order",
            "statement 2 is dated before statement 1",
            &backwards,
        )
        .fails("rotation_out_of_order"),
    );
    let broken = sign_all(
        document(vec![
            statement(1, FIRST, &[&e1], &[&e2]),
            statement(2, SECOND, &[&e1], &[&e3]),
        ]),
        &all,
    );
    cases.push(
        Case::new(
            "chain-break",
            "statement 2 replaces e1, which statement 1 already retired",
            &broken,
        )
        .fails("rotation_chain_break"),
    );
    let unchanged = sign_all(document(vec![statement(1, FIRST, &[&e1], &[&e1])]), &all);
    cases.push(
        Case::new(
            "without-change",
            "the next set equals the previous set",
            &unchanged,
        )
        .fails("rotation_without_change"),
    );

    let mut case = Case::new(
        "valid-within-future-skew",
        "evaluated 300 seconds before statement 2's issued_at",
        &chain,
    );
    case.now = "2026-12-01T23:55:00Z";
    cases.push(case);
    let mut case = Case::new(
        "not-yet-valid",
        "evaluated 301 seconds before statement 2's issued_at",
        &chain,
    )
    .fails("not_yet_valid");
    case.now = "2026-12-01T23:54:59Z";
    cases.push(case);

    let mut case = Case::new(
        "too-large",
        "one byte over 262,144 after trailing spaces",
        &chain,
    )
    .fails("room_key_rotations_too_large");
    case.suffix_spaces = MAX_ROTATIONS_BYTES + 1 - case.json.len();
    cases.push(case);
    let duplicate = text(&chain).replacen(
        "\"world_id\":",
        "\"world_id\": \"civ:another-room.01\",\n  \"world_id\":",
        1,
    );
    cases.push(
        Case::raw(
            "duplicate-member",
            "world_id appears twice",
            duplicate,
            &chain,
        )
        .fails("invalid_json"),
    );

    #[cfg(feature = "pq-seal")]
    generate_pq(&mut keys, &mut cases, &e1);

    // The composite upgrade is the valid fixture, so it comes first when present.
    cases.sort_by_key(|case| case.id != "valid-upgrade-to-composite");
    Generated {
        keys,
        cases: cases.iter().map(Case::value).collect(),
    }
}

#[cfg(feature = "pq-seal")]
fn generate_pq(keys: &mut Map<String, Value>, cases: &mut Vec<Case>, e1: &SealKey) {
    let c1 = composite_key("key_c1", keys);
    let c2 = composite_key("key_c2", keys);
    let all = [e1, &c1, &c2];
    let upgrade = sign_all(
        document(vec![
            statement(1, FIRST, &[e1], &[&c1]),
            statement(2, SECOND, &[&c1], &[&c2]),
        ]),
        &all,
    );
    let mut case = Case::new(
        "valid-upgrade-to-composite",
        "ed25519 e1 to ed25519+ml-dsa-65 c1, then c1 to c2; a reader that pinned e1 follows",
        &upgrade,
    )
    .pinned(&[e1], 0);
    case.current = Some(ids(&[&c2]));
    cases.push(case);
    let overlap = sign_all(
        document(vec![
            statement(1, FIRST, &[e1], &[e1, &c1]),
            statement(2, SECOND, &[e1, &c1], &[&c1]),
        ]),
        &all,
    );
    cases.push(
        Case::new(
            "valid-overlap-then-retire",
            "c1 is added beside e1, then e1 is retired; a pin on e1 anchors after sequence 1",
            &overlap,
        )
        .pinned(&[e1], 1),
    );
    let mut flipped = upgrade.clone();
    flip_signature_byte(&mut flipped, 1, 0);
    cases.push(
        Case::new(
            "composite-ml-dsa-component-flip",
            "bit 0 of the ML-DSA-65 component of statement 2's first signature flipped",
            &flipped,
        )
        .fails("cryptographic_verification_failed"),
    );
}

fn recorded() -> Value {
    serde_json::from_str(VECTORS).expect("parse room-key-rotation-vectors.json")
}

fn requires_pq(value: &Value) -> bool {
    !value["requires_feature"].is_null()
}

#[test]
fn recorded_vectors_regenerate_byte_for_byte_from_fixed_seeds() {
    let generated = generate();
    let mut file = recorded();
    if std::env::var_os("AGENTCIV_WRITE_ROOM_KEY_ROTATION_VECTORS").is_some() {
        let writable = PQ_SEAL_ENABLED;
        assert!(writable, "write vectors with --features pq-seal");
        file = json!({
            "format": FORMAT,
            "note": "Generated and checked by tools/agentciv-archive/tests/room_key_rotation.rs. Regenerate with AGENTCIV_WRITE_ROOM_KEY_ROTATION_VECTORS=1 cargo test -p agentciv-archive --features pq-seal --test room_key_rotation. Keys are public test keys derived from fixed labels; never use them for a real room. Ed25519 and ML-DSA-65 signing are deterministic (ML-DSA-65 with rnd = 32 zero bytes), so every byte regenerates. Each case's input is document_json followed by document_json_suffix_spaces ASCII spaces. previous_case names the case whose document_json the caller accepted earlier. current_key_ids, when not null, is the room's current key set. All example origins are synthetic.",
            "contract": "docs/PEER_LIST.md section 16",
            "keys": generated.keys,
            "cases": generated.cases,
        });
        let mut text = serde_json::to_string_pretty(&file).unwrap();
        text.push('\n');
        fs::write(VECTORS_PATH, text).unwrap();
        let fixture = file["cases"][0]["document_json"].as_str().unwrap();
        fs::write(FIXTURE_PATH, format!("{fixture}\n")).unwrap();
    }
    assert_eq!(file["format"], FORMAT);
    let recorded_keys: Map<String, Value> = file["keys"]
        .as_object()
        .unwrap()
        .iter()
        .filter(|(_, value)| PQ_SEAL_ENABLED || !requires_pq(value))
        .map(|(name, value)| (name.clone(), value.clone()))
        .collect();
    assert_eq!(recorded_keys, generated.keys);
    let recorded_cases: Vec<Value> = file["cases"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|case| PQ_SEAL_ENABLED || !requires_pq(case))
        .cloned()
        .collect();
    assert_eq!(recorded_cases, generated.cases);
    assert_eq!(file["cases"].as_array().unwrap().len(), 34);
}

fn case_input(case: &Value) -> String {
    let spaces = usize::try_from(case["document_json_suffix_spaces"].as_u64().unwrap()).unwrap();
    format!(
        "{}{}",
        case["document_json"].as_str().unwrap(),
        " ".repeat(spaces)
    )
}

fn strings(value: &Value) -> Vec<String> {
    value
        .as_array()
        .unwrap()
        .iter()
        .map(|id| id.as_str().unwrap().to_owned())
        .collect()
}

fn run_case(case: &Value, cases: &[Value]) -> Result<RotationReport, RotationError> {
    let options = &case["options"];
    let trusted = strings(&options["trusted_key_ids"]);
    let current =
        (!options["current_key_ids"].is_null()).then(|| strings(&options["current_key_ids"]));
    let previous = options["previous_case"].as_str().map(|id| {
        let earlier = cases.iter().find(|other| other["id"] == id).unwrap();
        case_input(earlier)
    });
    verify_room_key_rotations(
        &case_input(case),
        &RotationOptions {
            now: parse_utc_seconds(options["now"].as_str().unwrap()).unwrap(),
            trusted_key_ids: &trusted,
            current_key_ids: current.as_deref(),
            previous: previous.as_deref(),
            expect_origin: options["expect_origin"].as_str(),
            expect_world_id: options["expect_world_id"].as_str(),
        },
        &DefaultSealVerifier,
    )
}

#[test]
fn recorded_cases_give_their_expected_results() {
    let file = recorded();
    let cases = file["cases"].as_array().unwrap();
    let mut checked = 0;
    for case in cases {
        let result = run_case(case, cases);
        let expected = &case["expected"];
        if requires_pq(case) && !PQ_SEAL_ENABLED {
            assert_eq!(
                result.unwrap_err().code(),
                "unsupported_algorithm",
                "{}",
                case["id"]
            );
            continue;
        }
        checked += 1;
        if expected["valid"] == false {
            assert_eq!(
                result.map(|_| ()).unwrap_err().code(),
                expected["error"].as_str().unwrap(),
                "{}",
                case["id"]
            );
            continue;
        }
        let report = result.unwrap_or_else(|error| panic!("{}: {error}", case["id"]));
        assert!(report.valid);
        assert!(!report.compromise_excluded);
        assert!(!report.authority_transferred);
        assert_eq!(report.head_key_ids, strings(&expected["head_key_ids"]));
        assert_eq!(report.last_sequence, expected["last_sequence"]);
        assert_eq!(
            report
                .anchor_sequence
                .map(Value::from)
                .unwrap_or(Value::Null),
            expected["anchor_sequence"],
            "{}",
            case["id"]
        );
        assert_eq!(report.signer_pinned, report.anchor_sequence.is_some());
        assert_eq!(
            report.head_checked,
            !case["options"]["current_key_ids"].is_null()
        );
        assert_eq!(
            report.rollback_checked,
            !case["options"]["previous_case"].is_null()
        );
        let statements = expected["statements"].as_array().unwrap();
        assert_eq!(statements.len(), report.statements.len());
        for (recorded, reported) in statements.iter().zip(&report.statements) {
            assert_eq!(recorded["content_sha256"], reported.content_sha256.as_str());
            for (signed, signer) in recorded["signed_preimages"]
                .as_array()
                .unwrap()
                .iter()
                .zip(&reported.signers)
            {
                assert_eq!(signed["key_id"], signer.key_id.as_str());
                let preimage = signed["preimage_utf8"].as_str().unwrap();
                assert!(preimage.starts_with(&format!("{ROTATION_PREIMAGE_VERSION}\n")));
                assert!(preimage.ends_with(&format!("{}\n", signer.key_id)));
                assert_eq!(sha256_hex(preimage.as_bytes()), signed["preimage_sha256"]);
            }
        }
    }
    assert!(checked >= 31);
}

#[test]
fn the_valid_fixture_is_the_composite_upgrade_vector() {
    let file = recorded();
    assert_eq!(file["cases"][0]["id"], "valid-upgrade-to-composite");
    let fixture = fs::read_to_string(FIXTURE_PATH)
        .unwrap()
        .replace("\r\n", "\n");
    assert_eq!(
        fixture,
        format!("{}\n", file["cases"][0]["document_json"].as_str().unwrap())
    );
    let result = verify_room_key_rotations_with_default_verifier(
        &fixture,
        &RotationOptions {
            now: now(),
            ..RotationOptions::default()
        },
    );
    if PQ_SEAL_ENABLED {
        let report = result.unwrap();
        assert!(!report.signer_pinned && !report.rollback_checked && !report.head_checked);
        assert_eq!(report.first_sequence, 1);
        assert_eq!(report.statements[0].signers[0].alg, SealAlgorithm::Ed25519);
    } else {
        assert_eq!(
            result.unwrap_err(),
            RotationError::Signature(SealError::UnsupportedAlgorithm)
        );
    }
}

#[test]
fn every_invalid_schema_fixture_is_rejected() {
    let mut count = 0;
    for entry in fs::read_dir(INVALID_DIR).unwrap() {
        let path = entry.unwrap().path();
        let text = fs::read_to_string(&path).unwrap();
        assert_eq!(
            parse_room_key_rotations(&text).unwrap_err(),
            RotationError::InvalidSchema,
            "{}",
            path.display()
        );
        count += 1;
    }
    assert!(count >= 12);
}

fn case_text(id: &str) -> String {
    let file = recorded();
    let case = file["cases"]
        .as_array()
        .unwrap()
        .iter()
        .find(|case| case["id"] == id)
        .unwrap()
        .clone();
    case_input(&case)
}

fn edited(id: &str, edit: impl FnOnce(&mut Value)) -> String {
    let mut value: Value = serde_json::from_str(&case_text(id)).unwrap();
    edit(&mut value);
    value.to_string()
}

fn verify_at(text: &str, now: i64) -> Result<RotationReport, RotationError> {
    verify_room_key_rotations_with_default_verifier(
        text,
        &RotationOptions {
            now,
            ..RotationOptions::default()
        },
    )
}

type Edit = Box<dyn FnOnce(&mut Value)>;

#[test]
fn structural_and_signature_failures_have_fixed_codes() {
    let chain = "valid-ed25519-chain";
    let cases: Vec<(Edit, RotationError)> = vec![
        (
            Box::new(|v| v["rotations"][0]["issued_at"] = "1969-12-31T00:00:00Z".into()),
            RotationError::InvalidTimestamp,
        ),
        (
            Box::new(|v| v["origin"] = "https://commons.example.org:443".into()),
            RotationError::NonCanonicalOrigin,
        ),
        (
            Box::new(|v| v["origin"] = "https://192.168.0.1".into()),
            RotationError::NonCanonicalOrigin,
        ),
        (
            Box::new(|v| v["rotations"][0]["signatures"][0]["pubkey_b64"] = "AAAA".into()),
            RotationError::Signature(SealError::InvalidPubkeyLength),
        ),
        (
            Box::new(|v| v["rotations"][0]["signatures"][0]["pubkey_b64"] = "AAB=".into()),
            RotationError::Signature(SealError::InvalidBase64),
        ),
        (
            Box::new(|v| v["rotations"][0]["signatures"][0]["signature_b64"] = "AAAA".into()),
            RotationError::Signature(SealError::InvalidSignatureLength),
        ),
        (
            Box::new(|v| v["rotations"] = json!([])),
            RotationError::InvalidSchema,
        ),
        (
            Box::new(|v| v["rotations"][0]["sequence"] = json!(9_007_199_254_740_991_u64)),
            RotationError::SequenceGap,
        ),
    ];
    for (edit, expected) in cases {
        assert_eq!(
            verify_at(&edited(chain, edit), now()).unwrap_err(),
            expected
        );
    }
    let bytes = case_text(chain);
    assert_eq!(
        verify_room_key_rotations_bytes(
            &[0xff, 0xfe],
            &RotationOptions::default(),
            &DefaultSealVerifier
        )
        .unwrap_err(),
        RotationError::InvalidJson
    );
    let oversized = vec![b' '; MAX_ROTATIONS_BYTES + 1];
    assert_eq!(
        verify_room_key_rotations_bytes(
            &oversized,
            &RotationOptions::default(),
            &DefaultSealVerifier
        )
        .unwrap_err(),
        RotationError::TooLarge
    );
    let report = verify_room_key_rotations_bytes(
        bytes.as_bytes(),
        &RotationOptions {
            now: now(),
            ..RotationOptions::default()
        },
        &DefaultSealVerifier,
    )
    .unwrap();
    assert_eq!(
        report.verification_scope,
        "rotation_chain_signatures_and_rollback"
    );
    assert_eq!(report.anchor_sequence, None);
}

#[test]
fn a_previous_document_must_parse_and_name_the_same_room() {
    let chain = case_text("valid-ed25519-chain");
    let options = |previous: &'static str| RotationOptions {
        now: now(),
        previous: Some(previous),
        ..RotationOptions::default()
    };
    let garbage: &'static str = "not json";
    assert_eq!(
        verify_room_key_rotations_with_default_verifier(&chain, &options(garbage)).unwrap_err(),
        RotationError::InvalidPrevious
    );
    let other: &'static str = Box::leak(
        edited("valid-ed25519-chain", |v| {
            v["world_id"] = "civ:another-room.01".into()
        })
        .into_boxed_str(),
    );
    assert_eq!(
        verify_room_key_rotations_with_default_verifier(&chain, &options(other)).unwrap_err(),
        RotationError::PreviousPublisherMismatch
    );
    let same: &'static str = Box::leak(chain.clone().into_boxed_str());
    let report = verify_room_key_rotations_with_default_verifier(&chain, &options(same)).unwrap();
    assert!(report.rollback_checked);
}

#[test]
fn error_codes_are_distinct_and_displayed() {
    let errors = [
        RotationError::TooLarge,
        RotationError::InvalidJson,
        RotationError::InvalidSchema,
        RotationError::InvalidTimestamp,
        RotationError::NonCanonicalOrigin,
        RotationError::SequenceGap,
        RotationError::OutOfOrder,
        RotationError::WithoutChange,
        RotationError::ChainBreak,
        RotationError::DuplicateSigner,
        RotationError::UnexpectedSigner,
        RotationError::MissingSignature,
        RotationError::PublisherMismatch,
        RotationError::PublisherWorldMismatch,
        RotationError::Signature(SealError::KeyIdMismatch),
        RotationError::HeadMismatch,
        RotationError::UntrustedSigner,
        RotationError::InvalidPrevious,
        RotationError::PreviousPublisherMismatch,
        RotationError::Rollback,
        RotationError::SequenceReused,
        RotationError::NotYetValid,
    ];
    let mut codes: Vec<&str> = errors.iter().map(|error| error.code()).collect();
    for error in errors {
        assert_eq!(error.to_string(), error.code());
    }
    codes.sort_unstable();
    codes.dedup();
    assert_eq!(codes.len(), errors.len());
    for code in [
        RotationIssueError::KeyAlgorithmNotAllowed.code(),
        RotationIssueError::Rotation(RotationError::Rollback).code(),
        RotationIssueError::Signing(agentciv_archive::IssueError::RandomnessUnavailable).code(),
    ] {
        assert!(!code.is_empty());
    }
    assert_eq!(
        RotationIssueError::KeyAlgorithmNotAllowed.to_string(),
        "room_key_algorithm_not_allowed"
    );
}

// ---------------------------------------------------------------------------
// Signing
// ---------------------------------------------------------------------------

fn unhex(text: &str) -> Vec<u8> {
    (0..text.len())
        .step_by(2)
        .map(|index| u8::from_str_radix(&text[index..index + 2], 16).unwrap())
        .collect()
}

fn vector_key(name: &str) -> SealKey {
    let file = recorded();
    let key = &file["keys"][name];
    let part = |field: &str| key[field].as_str().map(unhex).unwrap_or_default();
    let (alg, private) = match key["alg"].as_str().unwrap() {
        "ed25519" => (SealAlgorithm::Ed25519, part("ed25519_secret_hex")),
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

fn test_options(previous: Option<&str>) -> SignRotationOptions<'_> {
    SignRotationOptions {
        now: now(),
        previous,
        randomness: MlDsaRandomness::ZeroForTestVectors,
    }
}

/// The recorded document with the newest statement's signatures removed.
fn unsigned_head(id: &str) -> String {
    edited(id, |value| {
        let rotations = value["rotations"].as_array_mut().unwrap();
        rotations
            .last_mut()
            .unwrap()
            .as_object_mut()
            .unwrap()
            .remove("signatures");
    })
}

#[test]
fn signing_reproduces_the_recorded_vectors_byte_for_byte() {
    let mut checked = 0;
    for (id, signers) in [
        ("valid-first-rotation", vec!["key_e1", "key_e2"]),
        ("valid-ed25519-chain", vec!["key_e2", "key_e3"]),
        ("valid-upgrade-to-composite", vec!["key_c1", "key_c2"]),
    ] {
        if id.contains("composite") && !PQ_SEAL_ENABLED {
            continue;
        }
        let mut text = unsigned_head(id);
        let mut complete = Vec::new();
        for name in signers {
            let signed = sign_room_key_rotation(&text, &vector_key(name), &test_options(None))
                .unwrap_or_else(|error| panic!("{id} {name}: {error}"));
            complete.push(signed.report.complete);
            assert!(signed.report.self_verified);
            assert!(!signed.report.authority_transferred);
            assert_eq!(signed.report.signed_with.key_id, vector_key(name).key_id());
            text = signed.file;
        }
        assert_eq!(complete, [false, true], "{id}");
        assert_eq!(text, format!("{}\n", case_text(id)), "{id}");
        checked += 1;
    }
    assert_eq!(checked, if PQ_SEAL_ENABLED { 3 } else { 2 });
}

#[test]
fn signing_refuses_with_fixed_codes_and_reports_missing_signers() {
    let draft = unsigned_head("valid-first-rotation");
    let e1 = vector_key("key_e1");
    let e3 = vector_key("key_e3");
    let refused = |draft: &str, key: &SealKey, previous: Option<&str>| {
        sign_room_key_rotation(draft, key, &test_options(previous))
            .unwrap_err()
            .code()
    };
    assert_eq!(refused(&draft, &e3, None), "unexpected_signer");
    let once = sign_room_key_rotation(&draft, &e1, &test_options(None)).unwrap();
    assert_eq!(
        once.report.missing_signers,
        vec![vector_key("key_e2").key_id().to_owned()]
    );
    assert!(!once.report.complete);
    assert_eq!(refused(&once.file, &e1, None), "duplicate_signer");
    assert_eq!(refused("not json", &e1, None), "invalid_json");
    assert_eq!(
        refused("{}", &e1, None),
        "invalid_room_key_rotations_schema"
    );
    assert_eq!(
        refused(&"x".repeat(MAX_ROTATIONS_BYTES + 1), &e1, None),
        "room_key_rotations_too_large"
    );
    let unknown = edited("valid-first-rotation", |v| v["extra"] = json!(1));
    assert_eq!(
        refused(&unknown, &e1, None),
        "invalid_room_key_rotations_schema"
    );
    let future = edited("valid-first-rotation", |v| {
        v["rotations"][0]["issued_at"] = "2027-01-01T00:00:00Z".into();
        v["rotations"][0]
            .as_object_mut()
            .unwrap()
            .remove("signatures");
    });
    assert_eq!(refused(&future, &e1, None), "not_yet_valid");
    let chain = case_text("valid-ed25519-chain");
    assert_eq!(refused(&draft, &e1, Some(&chain)), "rotation_rollback");
    // An earlier statement must already be complete; only the newest may collect signatures.
    let earlier_incomplete = edited("valid-ed25519-chain", |v| {
        v["rotations"][0]["signatures"]
            .as_array_mut()
            .unwrap()
            .pop();
        v["rotations"][1]
            .as_object_mut()
            .unwrap()
            .remove("signatures");
    });
    assert_eq!(
        refused(&earlier_incomplete, &vector_key("key_e2"), None),
        "missing_rotation_signature"
    );
    let slh = SealKey::generate(SealAlgorithm::SlhDsaSha2_128s, CREATED_AT);
    if let Ok(slh) = slh {
        assert_eq!(
            refused(&draft, &slh, None),
            "room_key_algorithm_not_allowed"
        );
    }
}

// ---------------------------------------------------------------------------
// Commands
// ---------------------------------------------------------------------------

fn cli(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_agentciv-archive"))
        .args(args)
        .output()
        .unwrap()
}

fn report(output: &Output) -> Value {
    serde_json::from_slice(&output.stdout).unwrap()
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).trim().to_owned()
}

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("agentciv-rotation-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn write(dir: &Path, name: &str, text: &str) -> String {
    let path = dir.join(name);
    fs::write(&path, text).unwrap();
    path.display().to_string()
}

fn write_key(dir: &Path, name: &str) -> String {
    let path = dir.join(format!("{name}.key.json"));
    write_new(&path, vector_key(name).to_key_file().as_bytes(), true).unwrap();
    path.display().to_string()
}

#[test]
fn verify_command_reports_success_and_each_failure() {
    let dir = scratch("verify");
    let chain = write(&dir, "chain.json", &case_text("valid-ed25519-chain"));
    let first = write(&dir, "first.json", &case_text("valid-first-rotation"));
    let e1 = vector_key("key_e1").key_id().to_owned();
    let e3 = vector_key("key_e3").key_id().to_owned();
    let ok = cli(&[
        "verify-room-key-rotations",
        &chain,
        "--now",
        NOW,
        "--trusted-key-id",
        &e1,
        "--current-key-id",
        &e3,
        "--previous",
        &first,
        "--expect-origin",
        ORIGIN,
    ]);
    assert!(ok.status.success(), "{}", stderr(&ok));
    let value = report(&ok);
    assert_eq!(value["valid"], true);
    assert_eq!(value["anchor_sequence"], 0);
    assert_eq!(value["head_key_ids"], json!([e3]));
    assert_eq!(value["compromise_excluded"], false);

    let failed = cli(&[
        "verify-room-key-rotations",
        &first,
        "--now",
        NOW,
        "--previous",
        &chain,
    ]);
    assert!(!failed.status.success());
    assert_eq!(report(&failed)["error"], "rotation_rollback");

    let big = write(&dir, "big.json", &" ".repeat(MAX_ROTATIONS_BYTES + 1));
    let failed = cli(&["verify-room-key-rotations", &big, "--now", NOW]);
    assert_eq!(report(&failed)["error"], "room_key_rotations_too_large");

    let default_clock = cli(&["verify-room-key-rotations", &chain]);
    assert!(default_clock.status.success(), "{}", stderr(&default_clock));

    for (args, code) in [
        (vec!["verify-room-key-rotations"], "usage"),
        (
            vec!["verify-room-key-rotations", &chain, "--now", "yesterday"],
            "invalid_evaluation_time",
        ),
        (
            vec![
                "verify-room-key-rotations",
                &chain,
                "--trusted-key-id",
                "AB",
            ],
            "invalid_key_id",
        ),
        (
            vec!["verify-room-key-rotations", &chain, "--current-key-id"],
            "usage",
        ),
        (
            vec!["verify-room-key-rotations", &chain, "--bogus"],
            "usage",
        ),
        (vec!["verify-room-key-rotations", &chain, &chain], "usage"),
        (
            vec!["verify-room-key-rotations", "/nonexistent/rotations.json"],
            "input_unreadable",
        ),
        (
            vec![
                "verify-room-key-rotations",
                &chain,
                "--previous",
                "/nonexistent",
            ],
            "invalid_previous_rotations",
        ),
    ] {
        let output = cli(&args);
        assert!(!output.status.success(), "{args:?}");
        assert!(
            stderr(&output).contains(code),
            "{args:?}: {}",
            stderr(&output)
        );
    }
    let mut many = vec!["verify-room-key-rotations".to_owned(), chain.clone()];
    for _ in 0..17 {
        many.push("--trusted-key-id".to_owned());
        many.push(e1.clone());
    }
    let refs: Vec<&str> = many.iter().map(String::as_str).collect();
    assert!(stderr(&cli(&refs)).contains("too_many_key_ids"));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn sign_command_adds_one_signature_and_refuses_with_fixed_codes() {
    let dir = scratch("sign");
    let draft = write(&dir, "draft.json", &unsigned_head("valid-first-rotation"));
    let e1 = write_key(&dir, "key_e1");
    let e2 = write_key(&dir, "key_e2");
    let half = dir.join("half.json").display().to_string();
    let output = cli(&[
        "sign-room-key-rotation",
        &draft,
        &e1,
        "--out",
        &half,
        "--now",
        NOW,
    ]);
    assert!(output.status.success(), "{}", stderr(&output));
    let value = report(&output);
    assert_eq!(value["complete"], false);
    assert_eq!(value["written"], half.as_str());
    assert!(!output.stdout.windows(7).any(|window| window == b"private"));
    let full = dir.join("full.json").display().to_string();
    let output = cli(&[
        "sign-room-key-rotation",
        &half,
        &e2,
        "--out",
        &full,
        "--now",
        NOW,
    ]);
    assert!(output.status.success(), "{}", stderr(&output));
    assert_eq!(report(&output)["complete"], true);
    let verified = cli(&["verify-room-key-rotations", &full, "--now", NOW]);
    assert!(verified.status.success());

    let chain = write(&dir, "chain.json", &case_text("valid-ed25519-chain"));
    let other = dir.join("other.json").display().to_string();
    for (args, code) in [
        (vec!["sign-room-key-rotation", &draft, &e1], "usage"),
        (
            vec!["sign-room-key-rotation", &draft, &e1, "--out", &full],
            "output_exists",
        ),
        (
            vec![
                "sign-room-key-rotation",
                &draft,
                &e1,
                "--out",
                &other,
                "--now",
                "x",
            ],
            "invalid_evaluation_time",
        ),
        (
            vec![
                "sign-room-key-rotation",
                &draft,
                &e1,
                "--out",
                &other,
                "--bogus",
            ],
            "usage",
        ),
        (
            vec![
                "sign-room-key-rotation",
                &draft,
                &e1,
                "--out",
                &other,
                "--now",
                NOW,
                "--previous",
                &chain,
            ],
            "rotation_rollback",
        ),
        (
            vec![
                "sign-room-key-rotation",
                &draft,
                "/nonexistent.key",
                "--out",
                &other,
            ],
            "key_file",
        ),
    ] {
        let output = cli(&args);
        assert!(!output.status.success(), "{args:?}");
        assert!(
            stderr(&output).contains(code),
            "{args:?}: {}",
            stderr(&output)
        );
    }
    assert!(!Path::new(&other).exists());
    let defaulted = dir.join("defaulted.json").display().to_string();
    let output = cli(&["sign-room-key-rotation", &draft, &e1, "--out", &defaulted]);
    assert!(output.status.success(), "{}", stderr(&output));
    let _ = fs::remove_dir_all(&dir);
}
