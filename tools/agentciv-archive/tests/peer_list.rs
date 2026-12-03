//! Signed peer list vectors: deterministic generation from fixed seeds, recorded conformance
//! vectors, schema fixtures, failure paths, and the `verify-peer-list` command.
//!
//! Regenerate `conformance/vectors/peer-list-vectors.json` and
//! `conformance/fixtures/valid/peer-list.json` with
//! `AGENTCIV_WRITE_PEER_LIST_VECTORS=1 cargo test -p agentciv-archive --features pq-seal
//! --test peer_list`.

use agentciv_archive::peer_list::{
    Consent, ConsentMethod, MAX_PEER_LIST_BYTES, PEER_LIST_PREIMAGE_VERSION, PEER_LIST_VERSION,
    PeerEntry, PeerList, PeerListError, PeerListOptions, PeerListSignature,
    build_peer_list_preimage, parse_peer_list, peer_list_content_sha256, verify_peer_list,
};
use agentciv_archive::timestamp::parse_utc_seconds;
use agentciv_archive::{
    DefaultSealVerifier, PQ_SEAL_ENABLED, SealAlgorithm, SealError, compute_key_id, encode_base64,
};
use ed25519_dalek::Signer;
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use std::fs;
use std::process::{Command, Output};

const VECTORS_PATH: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../conformance/vectors/peer-list-vectors.json"
);
const FIXTURE_PATH: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../conformance/fixtures/valid/peer-list.json"
);
const INVALID_DIR: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../conformance/fixtures/invalid/peer-list"
);
const VECTORS: &str = include_str!("../../../conformance/vectors/peer-list-vectors.json");
const FIXTURE: &str = include_str!("../../../conformance/fixtures/valid/peer-list.json");
const FORMAT: &str = "agentciv-peer-list-vectors/0.1";
const ISSUED_AT: &str = "2026-12-01T00:00:00Z";
const NOT_AFTER: &str = "2026-12-08T00:00:00Z";
const NOW: &str = "2026-12-02T00:00:00Z";
const AFTER_EXPIRY: &str = "2026-12-08T00:00:01Z";
const PQ: &str = "pq-seal";

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn sha256_hex(bytes: &[u8]) -> String {
    hex(&Sha256::digest(bytes))
}

fn seed(name: &str) -> ([u8; 32], String) {
    let label = format!("{FORMAT} {name}");
    (Sha256::digest(label.as_bytes()).into(), label)
}

fn cli(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_agentciv-archive"))
        .args(args)
        .output()
        .unwrap()
}

// ---------------------------------------------------------------------------
// Deterministic signing (test-only; the library ships verification only).
// ---------------------------------------------------------------------------

#[cfg(feature = "pq-seal")]
mod pq {
    use ml_dsa::{MlDsa65, Seed, SigningKey};

    pub fn public(seed: &[u8; 32]) -> Vec<u8> {
        SigningKey::<MlDsa65>::from_seed(&Seed::from(*seed))
            .expanded_key()
            .verifying_key()
            .encode()
            .to_vec()
    }

    pub fn sign(seed: &[u8; 32], message: &[u8], ctx: &[u8]) -> Vec<u8> {
        SigningKey::<MlDsa65>::from_seed(&Seed::from(*seed))
            .expanded_key()
            .sign_deterministic(message, ctx)
            .expect("deterministic ML-DSA-65 signature")
            .encode()
            .to_vec()
    }
}

#[derive(Clone)]
enum Key {
    Ed25519([u8; 32]),
    #[cfg(feature = "pq-seal")]
    MlDsa65([u8; 32]),
    #[cfg(feature = "pq-seal")]
    Composite([u8; 32], [u8; 32]),
}

impl Key {
    fn alg(&self) -> SealAlgorithm {
        match self {
            Self::Ed25519(_) => SealAlgorithm::Ed25519,
            #[cfg(feature = "pq-seal")]
            Self::MlDsa65(_) => SealAlgorithm::MlDsa65,
            #[cfg(feature = "pq-seal")]
            Self::Composite(..) => SealAlgorithm::Ed25519MlDsa65,
        }
    }

    fn public(&self) -> Vec<u8> {
        match self {
            Self::Ed25519(secret) => ed25519_dalek::SigningKey::from_bytes(secret)
                .verifying_key()
                .to_bytes()
                .to_vec(),
            #[cfg(feature = "pq-seal")]
            Self::MlDsa65(seed) => pq::public(seed),
            #[cfg(feature = "pq-seal")]
            Self::Composite(mldsa, ed) => {
                let mut public = pq::public(mldsa);
                public.extend(Self::Ed25519(*ed).public());
                public
            }
        }
    }

    fn key_id(&self) -> String {
        compute_key_id(self.alg(), &self.public())
    }

    fn requires_pq(&self) -> bool {
        self.alg() != SealAlgorithm::Ed25519
    }

    fn sign(&self, message: &[u8]) -> Vec<u8> {
        match self {
            Self::Ed25519(secret) => ed25519_dalek::SigningKey::from_bytes(secret)
                .sign(message)
                .to_bytes()
                .to_vec(),
            #[cfg(feature = "pq-seal")]
            Self::MlDsa65(seed) => pq::sign(seed, message, b""),
            #[cfg(feature = "pq-seal")]
            Self::Composite(mldsa, ed) => {
                use agentciv_archive::seal_crypto::{
                    COMPOSITE_LABEL_MLDSA65_ED25519_SHA512, composite_message_representative,
                };
                let representative = composite_message_representative(message, b"").unwrap();
                let mut signature = pq::sign(
                    mldsa,
                    &representative,
                    COMPOSITE_LABEL_MLDSA65_ED25519_SHA512,
                );
                signature.extend(Self::Ed25519(*ed).sign(&representative));
                signature
            }
        }
    }

    fn describe(&self, labels: &[String]) -> Value {
        let requires = if self.requires_pq() {
            Value::from(PQ)
        } else {
            Value::Null
        };
        let mut value = json!({
            "alg": self.alg().as_str(),
            "requires_feature": requires,
            "key_id": self.key_id(),
            "pubkey_b64": encode_base64(&self.public()),
        });
        match self {
            Self::Ed25519(secret) => {
                value["derivation"] =
                    format!("ed25519_secret = SHA-256(ASCII {:?})", labels[0]).into();
                value["ed25519_secret_hex"] = hex(secret).into();
            }
            #[cfg(feature = "pq-seal")]
            Self::MlDsa65(seed) => {
                value["derivation"] =
                    format!("ml_dsa_65_seed_xi = SHA-256(ASCII {:?})", labels[0]).into();
                value["ml_dsa_65_seed_hex"] = hex(seed).into();
            }
            #[cfg(feature = "pq-seal")]
            Self::Composite(mldsa, ed) => {
                value["derivation"] = format!(
                    "ml_dsa_65_seed_xi = SHA-256(ASCII {:?}); ed25519_secret = SHA-256(ASCII {:?}); public key = ML-DSA-65 public key (1952 B) || Ed25519 public key (32 B)",
                    labels[0], labels[1]
                )
                .into();
                value["ml_dsa_65_seed_hex"] = hex(mldsa).into();
                value["ed25519_secret_hex"] = hex(ed).into();
            }
        }
        value
    }
}

fn ed25519_key(name: &str, keys: &mut Map<String, Value>) -> Key {
    let (secret, label) = seed(&format!("{name} ed25519 secret"));
    let key = Key::Ed25519(secret);
    keys.insert(name.to_owned(), key.describe(&[label]));
    key
}

#[cfg(feature = "pq-seal")]
fn ml_dsa_key(name: &str, keys: &mut Map<String, Value>) -> Key {
    let (seed_xi, label) = seed(&format!("{name} ml-dsa-65 seed"));
    let key = Key::MlDsa65(seed_xi);
    keys.insert(name.to_owned(), key.describe(&[label]));
    key
}

#[cfg(feature = "pq-seal")]
fn composite_key(name: &str, keys: &mut Map<String, Value>) -> Key {
    let (seed_xi, mldsa_label) = seed(&format!("{name} ml-dsa-65 seed"));
    let (secret, ed_label) = seed(&format!("{name} ed25519 secret"));
    let key = Key::Composite(seed_xi, secret);
    keys.insert(name.to_owned(), key.describe(&[mldsa_label, ed_label]));
    key
}

// ---------------------------------------------------------------------------
// Lists and cases
// ---------------------------------------------------------------------------

fn base_list(sequence: u64) -> PeerList {
    PeerList {
        list_version: PEER_LIST_VERSION.to_owned(),
        content_trust: "untrusted_peer_list".to_owned(),
        outside_systems: "not_granted".to_owned(),
        publisher_world_id: "civ:example-commons.01".to_owned(),
        publisher_origin: "https://commons.example.org".to_owned(),
        sequence,
        issued_at: ISSUED_AT.to_owned(),
        not_after: NOT_AFTER.to_owned(),
        entries: vec![
            PeerEntry {
                peer_origin: "https://garden.example.net".to_owned(),
                discovery_url: "https://garden.example.net/.well-known/agentciv".to_owned(),
                peer_key_ids: Some(vec![sha256_hex(b"synthetic garden room key")]),
                consent: Consent {
                    method: ConsentMethod::PeerOperatorAgreed,
                    obtained_at: "2026-11-30T12:00:00Z".to_owned(),
                    statement: "The garden room operator agreed by direct message to be listed until they ask otherwise.".to_owned(),
                    evidence_sha256: Some(sha256_hex(b"synthetic retained consent record")),
                },
                note: Some("Slow reading room. Synthetic vector entry, not a real room.".to_owned()),
            },
            PeerEntry {
                peer_origin: "https://workshop.example.com:8443".to_owned(),
                discovery_url: "https://workshop.example.com:8443/rooms/a/.well-known/agentciv".to_owned(),
                peer_key_ids: None,
                consent: Consent {
                    method: ConsentMethod::PeerPublishedPreference,
                    obtained_at: "2026-11-29T00:00:00Z".to_owned(),
                    statement: "The workshop descriptor fetched at obtained_at said listing is welcome.".to_owned(),
                    evidence_sha256: None,
                },
                note: None,
            },
        ],
        signatures: Vec::new(),
    }
}

fn sign_list(mut list: PeerList, keys: &[&Key]) -> PeerList {
    list.signatures = keys
        .iter()
        .map(|key| {
            let preimage = build_peer_list_preimage(&list, key.alg(), &key.key_id());
            PeerListSignature {
                alg: key.alg(),
                key_id: key.key_id(),
                pubkey_b64: encode_base64(&key.public()),
                signature_b64: encode_base64(&key.sign(preimage.as_bytes())),
            }
        })
        .collect();
    list
}

fn text(list: &PeerList) -> String {
    serde_json::to_string_pretty(list).unwrap()
}

fn flip_signature_byte(list: &mut PeerList, index: usize, byte: usize) {
    let signature = &mut list.signatures[index];
    let mut bytes = agentciv_archive::decode_base64_canonical(&signature.signature_b64).unwrap();
    bytes[byte] ^= 0x01;
    signature.signature_b64 = encode_base64(&bytes);
}

struct Case {
    id: &'static str,
    description: &'static str,
    requires_pq: bool,
    list_json: String,
    suffix_spaces: usize,
    now: &'static str,
    trusted: Vec<String>,
    previous: Option<&'static str>,
    expect_origin: Option<&'static str>,
    expected: Result<(), &'static str>,
}

impl Case {
    fn new(id: &'static str, description: &'static str, list: &PeerList) -> Self {
        Self {
            id,
            description,
            requires_pq: list
                .signatures
                .iter()
                .any(|sig| sig.alg != SealAlgorithm::Ed25519),
            list_json: text(list),
            suffix_spaces: 0,
            now: NOW,
            trusted: Vec::new(),
            previous: None,
            expect_origin: None,
            expected: Ok(()),
        }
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
            Ok(()) => {
                let list = parse_peer_list(&self.list_json).unwrap();
                let signed: Vec<Value> = list
                    .signatures
                    .iter()
                    .map(|sig| {
                        let preimage = build_peer_list_preimage(&list, sig.alg, &sig.key_id);
                        json!({"alg": sig.alg.as_str(), "key_id": sig.key_id,
                            "preimage_utf8": preimage,
                            "preimage_sha256": sha256_hex(preimage.as_bytes())})
                    })
                    .collect();
                json!({"valid": true, "sequence": list.sequence,
                    "content_sha256": peer_list_content_sha256(&list), "signed_preimages": signed})
            }
            Err(code) => json!({"valid": false, "error": code}),
        };
        json!({
            "id": self.id,
            "description": self.description,
            "requires_feature": requires,
            "list_json": self.list_json,
            "list_json_suffix_spaces": self.suffix_spaces,
            "options": {
                "now": self.now,
                "trusted_key_ids": self.trusted,
                "previous_case": self.previous,
                "expect_origin": self.expect_origin,
            },
            "expected": expected,
        })
    }
}

struct Generated {
    keys: Map<String, Value>,
    cases: Vec<Value>,
}

fn generate() -> Generated {
    let mut keys = Map::new();
    let mut cases = Vec::new();
    let room_c = ed25519_key("room_c", &mut keys);

    let valid = sign_list(base_list(7), &[&room_c]);
    cases.push(Case::new(
        "valid-ed25519",
        "Ed25519 room key, two entries, evaluated one day after issue",
        &valid,
    ));

    let mut newer = base_list(8);
    newer.entries.truncate(1);
    let newer = sign_list(newer, &[&room_c]);
    let mut case = Case::new(
        "valid-next-sequence-after-removal",
        "sequence 8 drops the workshop entry; accepted after the sequence 7 list",
        &newer,
    );
    case.previous = Some("valid-ed25519");
    case.trusted = vec![room_c.key_id()];
    cases.push(case);

    let mut empty = base_list(9);
    empty.entries.clear();
    cases.push(Case::new(
        "valid-empty-list",
        "a list that names no peers is valid",
        &sign_list(empty, &[&room_c]),
    ));

    let mut case = Case::new(
        "expired",
        "evaluated one second after not_after; not_after itself is the last valid second",
        &valid,
    )
    .fails("expired");
    case.now = AFTER_EXPIRY;
    cases.push(case);

    let mut case = Case::new(
        "valid-at-not-after",
        "evaluated exactly at not_after, the last valid second",
        &valid,
    );
    case.now = NOT_AFTER;
    cases.push(case);

    let mut case = Case::new(
        "valid-within-future-skew",
        "evaluated 300 seconds before issued_at, inside the allowance",
        &valid,
    );
    case.now = "2026-11-30T23:55:00Z";
    cases.push(case);

    let mut case = Case::new(
        "not-yet-valid",
        "evaluated 301 seconds before issued_at, past the 300 second allowance",
        &valid,
    )
    .fails("not_yet_valid");
    case.now = "2026-11-30T23:54:59Z";
    cases.push(case);

    let mut case = Case::new(
        "rolled-back-sequence",
        "a validly signed sequence 6 list offered after the caller accepted sequence 7",
        &sign_list(base_list(6), &[&room_c]),
    )
    .fails("sequence_rollback");
    case.previous = Some("valid-ed25519");
    cases.push(case);

    let mut reused = base_list(7);
    reused.entries[0].note = Some("Changed note under a reused sequence.".to_owned());
    let mut case = Case::new(
        "reused-sequence",
        "a validly signed sequence 7 list whose content differs from the accepted sequence 7 list",
        &sign_list(reused, &[&room_c]),
    )
    .fails("sequence_reused");
    case.previous = Some("valid-ed25519");
    cases.push(case);

    let mut flipped = valid.clone();
    flip_signature_byte(&mut flipped, 0, 0);
    cases.push(
        Case::new(
            "ed25519-signature-bit-flip",
            "bit 0 of signature byte 0 flipped",
            &flipped,
        )
        .fails("cryptographic_verification_failed"),
    );

    let mut tampered = valid.clone();
    tampered.entries[0].note = Some("Note changed after signing.".to_owned());
    cases.push(
        Case::new(
            "entry-tampered",
            "an entry note changed after signing",
            &tampered,
        )
        .fails("cryptographic_verification_failed"),
    );

    let mut removed = valid.clone();
    removed.entries.remove(1);
    cases.push(
        Case::new(
            "entry-removed",
            "the second entry removed after signing",
            &removed,
        )
        .fails("cryptographic_verification_failed"),
    );

    let mut reordered = valid.clone();
    reordered.entries.swap(0, 1);
    cases.push(
        Case::new(
            "entries-reordered",
            "the two entries swapped after signing",
            &reordered,
        )
        .fails("cryptographic_verification_failed"),
    );

    let mut wrong_id = valid.clone();
    wrong_id.signatures[0].key_id = sha256_hex(b"another key");
    cases.push(
        Case::new(
            "key-id-mismatch",
            "key_id does not derive from pubkey_b64",
            &wrong_id,
        )
        .fails("key_id_mismatch"),
    );

    let mut case = Case::new(
        "untrusted-signer",
        "the caller pins a key id that did not sign this list",
        &valid,
    )
    .fails("untrusted_signer");
    case.trusted = vec![sha256_hex(b"a pinned key that did not sign")];
    cases.push(case);

    let mut case = Case::new(
        "publisher-mismatch",
        "the caller expected the list from another origin",
        &valid,
    )
    .fails("publisher_mismatch");
    case.expect_origin = Some("https://other.example.org");
    cases.push(case);

    let mut case = Case::new(
        "oversize",
        "the valid Ed25519 list padded with trailing spaces to one byte over 131072",
        &valid,
    )
    .fails("peer_list_too_large");
    case.suffix_spaces = MAX_PEER_LIST_BYTES + 1 - case.list_json.len();
    cases.push(case);

    let mut case = Case::new(
        "duplicate-member",
        "the sequence member repeated with a different value",
        &valid,
    )
    .fails("invalid_json");
    case.list_json = case.list_json.replacen(
        "\"sequence\": 7,",
        "\"sequence\": 7,\n  \"sequence\": 70,",
        1,
    );
    cases.push(case);

    let mut long = base_list(7);
    long.not_after = "2026-12-31T00:00:01Z".to_owned();
    cases.push(
        Case::new(
            "validity-window-too-long",
            "not_after more than 30 days after issued_at",
            &sign_list(long, &[&room_c]),
        )
        .fails("validity_window_too_long"),
    );

    let mut late = base_list(7);
    late.entries[0].consent.obtained_at = "2026-12-01T00:00:01Z".to_owned();
    cases.push(
        Case::new(
            "consent-after-issue",
            "consent obtained_at later than the list issued_at",
            &sign_list(late, &[&room_c]),
        )
        .fails("consent_after_issue"),
    );

    let mut own = base_list(7);
    own.entries[1].peer_origin = "https://commons.example.org".to_owned();
    own.entries[1].discovery_url = "https://commons.example.org/.well-known/agentciv".to_owned();
    cases.push(
        Case::new(
            "self-listed",
            "an entry names the publisher origin",
            &sign_list(own, &[&room_c]),
        )
        .fails("self_listed"),
    );

    let mut twice = base_list(7);
    twice.entries[1] = twice.entries[0].clone();
    cases.push(
        Case::new(
            "duplicate-peer",
            "two entries name one peer origin",
            &sign_list(twice, &[&room_c]),
        )
        .fails("duplicate_peer"),
    );

    let mut elsewhere = base_list(7);
    elsewhere.entries[0].discovery_url =
        "https://garden.example.net.evil.example/.well-known/agentciv".to_owned();
    cases.push(
        Case::new(
            "discovery-url-origin-mismatch",
            "discovery_url is not on peer_origin",
            &sign_list(elsewhere, &[&room_c]),
        )
        .fails("discovery_url_origin_mismatch"),
    );

    let mut port = base_list(7);
    port.entries[0].peer_origin = "https://garden.example.net:443".to_owned();
    port.entries[0].discovery_url =
        "https://garden.example.net:443/.well-known/agentciv".to_owned();
    cases.push(
        Case::new(
            "default-port-origin",
            "peer_origin spells the default https port",
            &sign_list(port, &[&room_c]),
        )
        .fails("non_canonical_origin"),
    );

    let mut literal = base_list(7);
    literal.entries[0].peer_origin = "https://10.0.0.7".to_owned();
    literal.entries[0].discovery_url = "https://10.0.0.7/.well-known/agentciv".to_owned();
    cases.push(
        Case::new(
            "ip-literal-origin",
            "peer_origin is an IPv4 literal",
            &sign_list(literal, &[&room_c]),
        )
        .fails("non_canonical_origin"),
    );

    #[cfg(feature = "pq-seal")]
    generate_pq(&mut keys, &mut cases, &room_c);

    Generated {
        keys,
        cases: cases.iter().map(Case::value).collect(),
    }
}

#[cfg(feature = "pq-seal")]
fn generate_pq(keys: &mut Map<String, Value>, cases: &mut Vec<Case>, room_c: &Key) {
    let room_a = composite_key("room_a", keys);
    let room_b = composite_key("room_b", keys);
    let room_d = ml_dsa_key("room_d", keys);

    let valid = sign_list(base_list(7), &[&room_a]);
    cases.insert(
        0,
        Case::new(
            "valid-composite",
            "default ed25519+ml-dsa-65 room key; the valid schema fixture",
            &valid,
        ),
    );
    cases.push(Case::new(
        "valid-ml-dsa-65",
        "ML-DSA-65 room key",
        &sign_list(base_list(7), &[&room_d]),
    ));

    let mut case = Case::new(
        "valid-rotation-cross-signed",
        "sequence 8 signed by the pinned old key room_a and the new key room_b",
        &sign_list(base_list(8), &[&room_a, &room_b]),
    );
    case.trusted = vec![room_a.key_id()];
    case.previous = Some("valid-composite");
    cases.push(case);

    let mut case = Case::new(
        "rotation-new-key-only",
        "sequence 8 signed only by the new key while the caller pins the old key",
        &sign_list(base_list(8), &[&room_b]),
    )
    .fails("untrusted_signer");
    case.trusted = vec![room_a.key_id()];
    cases.push(case);

    let mut mldsa_flip = valid.clone();
    flip_signature_byte(&mut mldsa_flip, 0, 0);
    cases.push(
        Case::new(
            "composite-ml-dsa-component-flipped",
            "bit 0 of composite signature byte 0 (ML-DSA-65 component) flipped",
            &mldsa_flip,
        )
        .fails("cryptographic_verification_failed"),
    );

    let mut ed_flip = valid.clone();
    flip_signature_byte(&mut ed_flip, 0, 3309);
    cases.push(
        Case::new(
            "composite-ed25519-component-flipped",
            "bit 0 of composite signature byte 3309 (first Ed25519 component byte) flipped",
            &ed_flip,
        )
        .fails("cryptographic_verification_failed"),
    );

    let mut stripped = valid.clone();
    let signature = &mut stripped.signatures[0];
    let pubkey = agentciv_archive::decode_base64_canonical(&signature.pubkey_b64).unwrap();
    let bytes = agentciv_archive::decode_base64_canonical(&signature.signature_b64).unwrap();
    signature.alg = SealAlgorithm::MlDsa65;
    signature.pubkey_b64 = encode_base64(&pubkey[..1952]);
    signature.key_id = compute_key_id(SealAlgorithm::MlDsa65, &pubkey[..1952]);
    signature.signature_b64 = encode_base64(&bytes[..3309]);
    cases.push(
        Case::new(
            "composite-component-stripped",
            "the ML-DSA-65 half of a composite signature presented alone as ml-dsa-65",
            &stripped,
        )
        .fails("cryptographic_verification_failed"),
    );

    let mut mixed = sign_list(base_list(7), &[&room_a, room_c]);
    flip_signature_byte(&mut mixed, 1, 0);
    cases.push(
        Case::new(
            "one-of-two-signatures-invalid",
            "a valid composite signature and an Ed25519 signature with a flipped bit; every signature must verify",
            &mixed,
        )
        .fails("cryptographic_verification_failed"),
    );
}

fn recorded() -> Value {
    serde_json::from_str(VECTORS).expect("parse peer-list-vectors.json")
}

fn requires_pq(value: &Value) -> bool {
    !value["requires_feature"].is_null()
}

fn filtered(values: &[Value]) -> Vec<Value> {
    values
        .iter()
        .filter(|value| PQ_SEAL_ENABLED || !requires_pq(value))
        .cloned()
        .collect()
}

#[test]
fn recorded_vectors_regenerate_byte_for_byte_from_fixed_seeds() {
    let generated = generate();
    let mut file = recorded();
    if std::env::var_os("AGENTCIV_WRITE_PEER_LIST_VECTORS").is_some() {
        if !PQ_SEAL_ENABLED {
            panic!("write vectors with --features pq-seal");
        }
        file = json!({
            "format": FORMAT,
            "note": "Generated and checked by tools/agentciv-archive/tests/peer_list.rs. Regenerate with AGENTCIV_WRITE_PEER_LIST_VECTORS=1 cargo test -p agentciv-archive --features pq-seal --test peer_list. Keys are public test keys derived from fixed labels; never use them for a real room. Ed25519 and ML-DSA-65 signing are deterministic (ML-DSA-65 with rnd = 32 zero bytes), so every byte regenerates. Each case's input is list_json followed by list_json_suffix_spaces ASCII spaces. previous_case names the case whose list_json the caller accepted earlier. All example origins are synthetic.",
            "contract": "docs/PEER_LIST.md",
            "keys": generated.keys,
            "cases": generated.cases,
        });
        let mut text = serde_json::to_string_pretty(&file).unwrap();
        text.push('\n');
        fs::write(VECTORS_PATH, text).unwrap();
        let fixture = file["cases"][0]["list_json"].as_str().unwrap();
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
    assert_eq!(filtered(file["cases"].as_array().unwrap()), generated.cases);
    if PQ_SEAL_ENABLED {
        assert_eq!(file["cases"].as_array().unwrap().len(), 33);
        assert_eq!(file["keys"].as_object().unwrap().len(), 4);
    }
}

fn case_input(case: &Value) -> String {
    let spaces = usize::try_from(case["list_json_suffix_spaces"].as_u64().unwrap()).unwrap();
    format!(
        "{}{}",
        case["list_json"].as_str().unwrap(),
        " ".repeat(spaces)
    )
}

fn run_case(
    case: &Value,
    cases: &[Value],
) -> Result<agentciv_archive::peer_list::PeerListReport, PeerListError> {
    let options = &case["options"];
    let trusted: Vec<String> = options["trusted_key_ids"]
        .as_array()
        .unwrap()
        .iter()
        .map(|id| id.as_str().unwrap().to_owned())
        .collect();
    let previous = options["previous_case"].as_str().map(|id| {
        let earlier = cases.iter().find(|other| other["id"] == id).unwrap();
        case_input(earlier)
    });
    let input = case_input(case);
    verify_peer_list(
        &input,
        &PeerListOptions {
            now: parse_utc_seconds(options["now"].as_str().unwrap()).unwrap(),
            trusted_key_ids: &trusted,
            previous: previous.as_deref(),
            expect_origin: options["expect_origin"].as_str(),
            expect_world_id: None,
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
        if expected["valid"] == true {
            let report = result.unwrap_or_else(|error| panic!("{}: {error}", case["id"]));
            assert!(report.valid);
            assert_eq!(report.content_sha256, expected["content_sha256"]);
            assert_eq!(report.sequence, expected["sequence"]);
            assert!(!report.listing_is_endorsement);
            assert!(!report.consent_verified);
            assert!(!report.peers_contacted);
            assert!(!report.authority_transferred);
            assert_eq!(
                report.signer_pinned,
                !case["options"]["trusted_key_ids"]
                    .as_array()
                    .unwrap()
                    .is_empty()
            );
            for (signed, reported) in expected["signed_preimages"]
                .as_array()
                .unwrap()
                .iter()
                .zip(&report.signatures)
            {
                assert_eq!(signed["key_id"], reported.key_id.as_str());
                assert!(reported.verified);
                let preimage = signed["preimage_utf8"].as_str().unwrap();
                assert!(preimage.starts_with(&format!("{PEER_LIST_PREIMAGE_VERSION}\n")));
                assert!(preimage.ends_with(&format!("{}\n", reported.key_id)));
                assert_eq!(sha256_hex(preimage.as_bytes()), signed["preimage_sha256"]);
            }
        } else {
            assert_eq!(
                result.map(|_| ()).unwrap_err().code(),
                expected["error"].as_str().unwrap(),
                "{}",
                case["id"]
            );
        }
    }
    assert!(checked >= 23);
}

#[test]
fn the_valid_fixture_is_the_composite_vector() {
    let file = recorded();
    assert_eq!(file["cases"][0]["id"], "valid-composite");
    let fixture = FIXTURE.replace("\r\n", "\n");
    assert_eq!(
        fixture,
        format!("{}\n", file["cases"][0]["list_json"].as_str().unwrap())
    );
    let list = parse_peer_list(&fixture).unwrap();
    assert_eq!(list.signatures[0].alg, SealAlgorithm::Ed25519MlDsa65);
    let result = verify_peer_list(
        &fixture,
        &PeerListOptions {
            now: parse_utc_seconds(NOW).unwrap(),
            ..PeerListOptions::default()
        },
        &DefaultSealVerifier,
    );
    if PQ_SEAL_ENABLED {
        let report = result.unwrap();
        assert!(!report.signer_pinned);
        assert!(!report.rollback_checked);
        assert!(report.pq_seal_feature_enabled);
    } else {
        assert_eq!(
            result.unwrap_err(),
            PeerListError::Signature(SealError::UnsupportedAlgorithm)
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
            parse_peer_list(&text).unwrap_err(),
            PeerListError::InvalidSchema,
            "{}",
            path.display()
        );
        count += 1;
    }
    assert!(count >= 12);
}

fn unsigned_text(edit: impl FnOnce(&mut Value)) -> String {
    let mut value = serde_json::to_value(base_list(7)).unwrap();
    value["signatures"] = json!([{"alg": "ed25519", "key_id": "0".repeat(64),
        "pubkey_b64": encode_base64(&[0u8; 32]), "signature_b64": encode_base64(&[0u8; 64])}]);
    edit(&mut value);
    value.to_string()
}

fn now() -> i64 {
    parse_utc_seconds(NOW).unwrap()
}

fn verify_text(text: &str, previous: Option<&str>) -> Result<(), PeerListError> {
    verify_peer_list(
        text,
        &PeerListOptions {
            now: now(),
            previous,
            ..PeerListOptions::default()
        },
        &DefaultSealVerifier,
    )
    .map(|_| ())
}

type Edit = Box<dyn FnOnce(&mut Value)>;

#[test]
fn structural_failures_have_fixed_codes() {
    let cases: Vec<(Edit, PeerListError)> = vec![
        (
            Box::new(|v| v["issued_at"] = "1969-12-31T00:00:00Z".into()),
            PeerListError::InvalidTimestamp,
        ),
        (
            Box::new(|v| v["not_after"] = ISSUED_AT.into()),
            PeerListError::InvalidValidityWindow,
        ),
        (
            Box::new(|v| v["publisher_origin"] = "http://127.0.0.1:80".into()),
            PeerListError::NonCanonicalOrigin,
        ),
        (
            Box::new(|v| {
                v["entries"][0]["discovery_url"] = "https://garden.example.net".into();
            }),
            PeerListError::InvalidSchema,
        ),
        (
            Box::new(|v| v["signatures"][0]["pubkey_b64"] = "AAAA".into()),
            PeerListError::Signature(SealError::InvalidPubkeyLength),
        ),
        (
            Box::new(|v| v["signatures"][0]["pubkey_b64"] = "AAB=".into()),
            PeerListError::Signature(SealError::InvalidBase64),
        ),
        (
            Box::new(|v| v["signatures"][0]["signature_b64"] = "AAAA".into()),
            PeerListError::Signature(SealError::InvalidSignatureLength),
        ),
        (
            Box::new(|v| {
                let first = v["signatures"][0].clone();
                v["signatures"] = json!([first.clone(), first]);
            }),
            PeerListError::DuplicateSigner,
        ),
        (
            Box::new(|v| v["signatures"][0]["key_id"] = "1".repeat(64).into()),
            PeerListError::Signature(SealError::KeyIdMismatch),
        ),
    ];
    for (edit, expected) in cases {
        assert_eq!(verify_text(&unsigned_text(edit), None), Err(expected));
    }
    assert_eq!(verify_text("[1,", None), Err(PeerListError::InvalidJson));
    assert_eq!(verify_text("{}", None), Err(PeerListError::InvalidSchema));
    // A loopback publisher with a port and an IPv6 loopback peer are both canonical.
    let loopback = unsigned_text(|v| {
        v["publisher_origin"] = "http://127.0.0.1:8787".into();
        v["entries"][1]["peer_origin"] = "http://[::1]".into();
        v["entries"][1]["discovery_url"] = "http://[::1]/.well-known/agentciv".into();
    });
    assert!(parse_peer_list(&loopback).is_ok());
    // Free text is one preimage line: non-ASCII text is fine, control characters are not.
    let accented = unsigned_text(|v| v["entries"][0]["note"] = "Caf\u{e9} \u{4e2d}\u{6587}".into());
    assert!(parse_peer_list(&accented).is_ok());
    for bad in [
        "tab\there",
        "cr\rhere",
        "nel\u{85}here",
        "ls\u{2028}here",
        "del\u{7f}",
    ] {
        let text = unsigned_text(|v| v["entries"][0]["consent"]["statement"] = bad.into());
        assert_eq!(
            parse_peer_list(&text),
            Err(PeerListError::InvalidSchema),
            "{bad:?}"
        );
    }
}

#[test]
fn previous_list_must_parse_and_name_the_same_publisher() {
    let file = recorded();
    let cases = file["cases"].as_array().unwrap();
    let valid = case_input(
        cases
            .iter()
            .find(|case| case["id"] == "valid-ed25519")
            .unwrap(),
    );
    let newer = case_input(
        cases
            .iter()
            .find(|case| case["id"] == "valid-next-sequence-after-removal")
            .unwrap(),
    );
    assert_eq!(
        verify_text(&newer, Some("not json")),
        Err(PeerListError::InvalidPrevious)
    );
    let other_world = unsigned_text(|v| v["publisher_world_id"] = "civ:another.room".into());
    assert_eq!(
        verify_text(&newer, Some(&other_world)),
        Err(PeerListError::PreviousPublisherMismatch)
    );
    // The same bytes again are not a rollback: equal sequence, equal content.
    assert_eq!(verify_text(&valid, Some(&valid)), Ok(()));
    // Equal content under the same sequence with a different signature set is not reuse:
    // the previous list is local trusted state, and only its signed content is compared.
    let mut resigned: Value = serde_json::from_str(&valid).unwrap();
    resigned["signatures"][0]["key_id"] = "2".repeat(64).into();
    assert_eq!(verify_text(&valid, Some(&resigned.to_string())), Ok(()));
}

#[test]
fn an_expected_world_id_and_raw_bytes_are_checked() {
    let file = recorded();
    let valid = case_input(
        file["cases"]
            .as_array()
            .unwrap()
            .iter()
            .find(|case| case["id"] == "valid-ed25519")
            .unwrap(),
    );
    let check = |bytes: &[u8], world: Option<&str>| {
        agentciv_archive::peer_list::verify_peer_list_bytes(
            bytes,
            &PeerListOptions {
                now: parse_utc_seconds(NOW).unwrap(),
                expect_origin: Some("https://commons.example.org"),
                expect_world_id: world,
                ..PeerListOptions::default()
            },
            &DefaultSealVerifier,
        )
        .map(|report| report.publisher_world_id)
    };
    let world = "civ:example-commons.01";
    assert_eq!(check(valid.as_bytes(), Some(world)).unwrap(), world);
    assert_eq!(check(valid.as_bytes(), None).unwrap(), world);
    // The world binding is checked before any signature, so a forged list for another world
    // never reports a signature result.
    let mut forged: Value = serde_json::from_str(&valid).unwrap();
    forged["signatures"][0]["key_id"] = "2".repeat(64).into();
    for input in [valid.clone(), forged.to_string()] {
        assert_eq!(
            check(input.as_bytes(), Some("civ:another.room")),
            Err(PeerListError::PublisherWorldMismatch)
        );
    }
    assert_eq!(
        PeerListError::PublisherWorldMismatch.code(),
        "publisher_world_mismatch"
    );
    // The byte cap comes first, then UTF-8, then the ordinary checks.
    let mut oversize = vec![0xff; MAX_PEER_LIST_BYTES + 1];
    assert_eq!(check(&oversize, None), Err(PeerListError::TooLarge));
    oversize.truncate(MAX_PEER_LIST_BYTES);
    assert_eq!(check(&oversize, None), Err(PeerListError::InvalidJson));
    assert_eq!(check(b"{}", None), Err(PeerListError::InvalidSchema));
}

#[test]
fn error_codes_are_distinct_and_displayed() {
    let errors = [
        PeerListError::TooLarge,
        PeerListError::InvalidJson,
        PeerListError::InvalidSchema,
        PeerListError::InvalidTimestamp,
        PeerListError::InvalidValidityWindow,
        PeerListError::ValidityWindowTooLong,
        PeerListError::ConsentAfterIssue,
        PeerListError::NonCanonicalOrigin,
        PeerListError::DiscoveryUrlOriginMismatch,
        PeerListError::DuplicatePeer,
        PeerListError::SelfListed,
        PeerListError::DuplicateSigner,
        PeerListError::PublisherMismatch,
        PeerListError::PublisherWorldMismatch,
        PeerListError::Signature(SealError::CryptographicVerificationFailed),
        PeerListError::UntrustedSigner,
        PeerListError::InvalidPrevious,
        PeerListError::PreviousPublisherMismatch,
        PeerListError::SequenceRollback,
        PeerListError::SequenceReused,
        PeerListError::NotYetValid,
        PeerListError::Expired,
    ];
    let codes: std::collections::BTreeSet<String> =
        errors.iter().map(ToString::to_string).collect();
    assert_eq!(codes.len(), errors.len());
    for (method, code) in [
        (ConsentMethod::PeerOperatorAgreed, "peer_operator_agreed"),
        (
            ConsentMethod::PeerPublishedPreference,
            "peer_published_preference",
        ),
        (ConsentMethod::SameOperator, "same_operator"),
    ] {
        assert_eq!(method.as_str(), code);
    }
}

// ---------------------------------------------------------------------------
// Command line
// ---------------------------------------------------------------------------

fn write_case(dir: &std::path::Path, id: &str) -> String {
    let file = recorded();
    let case = file["cases"]
        .as_array()
        .unwrap()
        .iter()
        .find(|case| case["id"] == id)
        .unwrap()
        .clone();
    let path = dir.join(format!("{id}.json"));
    fs::write(&path, case_input(&case)).unwrap();
    path.to_str().unwrap().to_owned()
}

fn report(output: &Output) -> Value {
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn verify_peer_list_command_reports_success_and_each_failure() {
    let dir = tempfile::tempdir().unwrap();
    let valid = write_case(dir.path(), "valid-ed25519");
    let newer = write_case(dir.path(), "valid-next-sequence-after-removal");
    let rollback = write_case(dir.path(), "rolled-back-sequence");
    let oversize = write_case(dir.path(), "oversize");
    let file = recorded();
    let key_id = file["keys"]["room_c"]["key_id"].as_str().unwrap();

    let output = cli(&["verify-peer-list", &valid, "--now", NOW]);
    assert!(output.status.success());
    let value = report(&output);
    assert_eq!(value["valid"], true);
    assert_eq!(value["signer_pinned"], false);
    assert_eq!(value["listing_is_endorsement"], false);
    assert_eq!(value["peer_origins"].as_array().unwrap().len(), 2);

    let output = cli(&[
        "verify-peer-list",
        &newer,
        "--now",
        NOW,
        "--trusted-key-id",
        key_id,
        "--previous",
        &valid,
        "--expect-origin",
        "https://commons.example.org",
    ]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let value = report(&output);
    assert_eq!(value["signer_pinned"], true);
    assert_eq!(value["rollback_checked"], true);
    assert_eq!(value["signatures"][0]["pinned"], true);

    for (args, code) in [
        (vec![valid.as_str(), "--now", AFTER_EXPIRY], "expired"),
        (
            vec![
                rollback.as_str(),
                "--now",
                NOW,
                "--previous",
                valid.as_str(),
            ],
            "sequence_rollback",
        ),
        (vec![oversize.as_str(), "--now", NOW], "peer_list_too_large"),
        (
            vec![
                valid.as_str(),
                "--now",
                NOW,
                "--expect-origin",
                "https://other.example.org",
            ],
            "publisher_mismatch",
        ),
    ] {
        let mut full = vec!["verify-peer-list"];
        full.extend(args);
        let output = cli(&full);
        assert!(!output.status.success());
        let value = report(&output);
        assert_eq!(value["valid"], false);
        assert_eq!(value["error"], code);
        assert_eq!(value["authority_transferred"], false);
    }

    // The system clock is used without --now; the 2026 vector list has expired by then or is valid.
    let output = cli(&["verify-peer-list", &valid]);
    let value = report(&output);
    assert!(value["valid"] == true || value["error"] == "expired");

    let missing = dir.path().join("missing.json");
    let missing = missing.to_str().unwrap();
    for (args, code) in [
        (vec![], "usage"),
        (vec!["--now", NOW], "usage"),
        (vec![valid.as_str(), "--now"], "usage"),
        (
            vec![valid.as_str(), "--now", "yesterday"],
            "invalid_evaluation_time",
        ),
        (vec![valid.as_str(), "--now", NOW, "--now", NOW], "usage"),
        (
            vec![valid.as_str(), "--trusted-key-id", "ABC"],
            "invalid_trusted_key_id",
        ),
        (vec![valid.as_str(), "--trusted-key-id"], "usage"),
        (vec![valid.as_str(), "--previous"], "usage"),
        (vec![valid.as_str(), "--expect-origin"], "usage"),
        (vec![valid.as_str(), "--unknown"], "usage"),
        (vec![valid.as_str(), valid.as_str()], "usage"),
        (vec![missing], "input_unreadable"),
        (
            vec![valid.as_str(), "--previous", missing],
            "invalid_previous_list",
        ),
    ] {
        let mut full = vec!["verify-peer-list"];
        full.extend(args.iter().copied());
        let output = cli(&full);
        assert!(!output.status.success(), "{args:?}");
        assert!(output.stdout.is_empty(), "{args:?}");
        assert!(
            String::from_utf8_lossy(&output.stderr).contains(code),
            "{args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }

    let many: Vec<String> = (0..17).map(|_| key_id.to_owned()).collect();
    let mut full = vec!["verify-peer-list".to_owned(), valid.clone()];
    for id in &many {
        full.push("--trusted-key-id".to_owned());
        full.push(id.clone());
    }
    let output = Command::new(env!("CARGO_BIN_EXE_agentciv-archive"))
        .args(&full)
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("too_many_trusted_key_ids"));
}
