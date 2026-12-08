//! Signed peer referrals: issuing, verification, recorded conformance vectors, every refusal,
//! the seen ledger, and the `sign-referral` and `verify-referral` commands.
//!
//! Regenerate `conformance/vectors/peer-referral-vectors.json` with
//! `AGENTCIV_WRITE_PEER_REFERRAL_VECTORS=1 cargo test -p agentciv-archive --features pq-seal
//! --test referral`.
//!
//! Every key here is a public test key derived from a fixed label. No real key is created.

use agentciv_archive::issue::files::write_new;
use agentciv_archive::issue::{MlDsaRandomness, SealKey};
use agentciv_archive::referral::{
    MAX_REFERRAL_BYTES, MAX_SEEN_ENTRIES, MAX_SEEN_LEDGER_BYTES, REFERRAL_PREIMAGE_V1,
    REFERRAL_PREIMAGE_V2, Referral, ReferralError, ReferralIssueError, ReferralOptions,
    SEEN_LEDGER_VERSION, SeenEntry, SignReferralOptions, build_referral_preimage, parse_referral,
    parse_seen_ledger, record_seen, referral_algorithm_allowed, sign_referral, verify_referral,
    verify_referral_with_default_verifier,
};
use agentciv_archive::timestamp::parse_utc_seconds;
use agentciv_archive::{DefaultSealVerifier, PQ_SEAL_ENABLED, SealAlgorithm, SealError};
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

#[cfg(feature = "pq-seal")]
const VECTORS_PATH: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../conformance/vectors/peer-referral-vectors.json"
);
const VECTORS: &str = include_str!("../../../conformance/vectors/peer-referral-vectors.json");
const PREIMAGE_VECTORS: &str =
    include_str!("../../../conformance/vectors/pq-preimage-vectors.json");
const FIXTURE: &str = include_str!("../../../conformance/fixtures/valid/peer-referral.json");
const INVALID_DIR: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../conformance/fixtures/invalid/peer-referral"
);
const FORMAT: &str = "agentciv-peer-referral-vectors/0.1";
const CREATED_AT: &str = "2026-12-01T00:00:00Z";
const ISSUED_AT: &str = "2026-12-01T00:00:00Z";
const EXPIRES_AT: &str = "2026-12-08T00:00:00Z";
const NOW: &str = "2026-12-02T00:00:00Z";
const AUDIENCE: &str = "civ:example-reader.01";
const PQ: &str = "pq-seal";

fn seconds(text: &str) -> i64 {
    parse_utc_seconds(text).unwrap()
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn sha256_hex(bytes: &[u8]) -> String {
    hex(&Sha256::digest(bytes))
}

fn seed(name: &str, part: &str) -> (Vec<u8>, String) {
    let label = format!("{FORMAT} {name} {part}");
    (Sha256::digest(label.as_bytes()).to_vec(), label)
}

/// A test key rebuilt from fixed labels, with the public description the vector file records.
fn test_key(name: &str, alg: SealAlgorithm) -> (SealKey, Value) {
    let (ed, ed_label) = seed(name, "ed25519 secret");
    let (ml, ml_label) = seed(name, "ml-dsa-65 seed");
    let mut described = json!({"alg": alg.as_str()});
    let private = match alg {
        SealAlgorithm::Ed25519 => {
            described["derivation"] =
                format!("ed25519_secret = SHA-256(ASCII {ed_label:?})").into();
            described["ed25519_secret_hex"] = hex(&ed).into();
            ed
        }
        SealAlgorithm::MlDsa65 => {
            described["derivation"] =
                format!("ml_dsa_65_seed_xi = SHA-256(ASCII {ml_label:?})").into();
            described["ml_dsa_65_seed_hex"] = hex(&ml).into();
            ml
        }
        _ => {
            described["derivation"] = format!(
                "ml_dsa_65_seed_xi = SHA-256(ASCII {ml_label:?}); ed25519_secret = SHA-256(ASCII {ed_label:?}); public key = ML-DSA-65 public key (1952 B) || Ed25519 public key (32 B)"
            )
            .into();
            described["ml_dsa_65_seed_hex"] = hex(&ml).into();
            described["ed25519_secret_hex"] = hex(&ed).into();
            [ml, ed].concat()
        }
    };
    let key = SealKey::from_private_key(alg, &private, CREATED_AT).unwrap();
    described["key_id"] = key.key_id().into();
    described["requires_feature"] = if alg == SealAlgorithm::Ed25519 {
        Value::Null
    } else {
        PQ.into()
    };
    (key, described)
}

fn ed25519(name: &str) -> SealKey {
    test_key(name, SealAlgorithm::Ed25519).0
}

fn draft() -> Value {
    json!({
        "referral_version": "agentciv-peer-referral/0.1-draft",
        "referral_id": "7b1e5c2a-9d43-4f6e-8a10-3c5d7e9f0b21",
        "content_trust": "untrusted_peer_referral",
        "outside_systems": "not_granted",
        "world_id": "civ:example-commons.01",
        "profile": "http-commons/0.1-draft",
        "endpoint_url": "https://commons.example.org/worlds/example-commons",
        "retention_seconds": 604_800,
        "issued_at": ISSUED_AT,
        "expires_at": EXPIRES_AT,
        "summary": "Synthetic vector referral; not a real room."
    })
}

fn with(mut value: Value, member: &str, new: Value) -> Value {
    value[member] = new;
    value
}

fn deterministic(now: &str) -> SignReferralOptions {
    SignReferralOptions {
        now: seconds(now),
        randomness: MlDsaRandomness::ZeroForTestVectors,
    }
}

/// Issue `draft` with `key`, deterministically, at a time inside the draft's own window.
fn issue(draft: &Value, key: &SealKey) -> String {
    let at = draft["issued_at"].as_str().unwrap();
    sign_referral(&draft.to_string(), key, &deterministic(at))
        .unwrap()
        .file
}

/// Change one member of an issued referral without re-signing it.
fn altered(file: &str, member: &str, new: Value) -> String {
    let mut referral: Referral = serde_json::from_str(file).unwrap();
    let mut value = serde_json::to_value(&referral).unwrap();
    if new.is_null() {
        value.as_object_mut().unwrap().remove(member);
    } else {
        value[member] = new;
    }
    referral = serde_json::from_value(value).unwrap();
    let mut text = serde_json::to_string_pretty(&referral).unwrap();
    text.push('\n');
    text
}

fn ledger(entries: &[SeenEntry]) -> String {
    json!({"ledger_version": SEEN_LEDGER_VERSION, "entries": entries}).to_string()
}

struct Case {
    id: &'static str,
    description: &'static str,
    requires_pq: bool,
    referral_json: String,
    suffix_spaces: usize,
    now: &'static str,
    trusted: Vec<String>,
    audiences: Vec<&'static str>,
    require_audience: bool,
    seen: Option<String>,
    expected: Result<(), &'static str>,
}

impl Case {
    fn new(id: &'static str, description: &'static str, file: &str, pinned: &SealKey) -> Self {
        Self {
            id,
            description,
            requires_pq: false,
            referral_json: file.to_owned(),
            suffix_spaces: 0,
            now: NOW,
            trusted: vec![pinned.key_id().to_owned()],
            audiences: Vec::new(),
            require_audience: false,
            seen: None,
            expected: Ok(()),
        }
    }

    fn fails(mut self, code: &'static str) -> Self {
        self.expected = Err(code);
        self
    }

    fn at(mut self, now: &'static str) -> Self {
        self.now = now;
        self
    }

    fn audience(mut self, name: &'static str) -> Self {
        self.audiences.push(name);
        self
    }

    fn seen(mut self, ledger: String) -> Self {
        self.seen = Some(ledger);
        self
    }

    fn input(&self) -> String {
        format!("{}{}", self.referral_json, " ".repeat(self.suffix_spaces))
    }

    fn run(&self) -> Result<agentciv_archive::referral::ReferralReport, ReferralError> {
        let audiences: Vec<String> = self.audiences.iter().map(|&name| name.to_owned()).collect();
        verify_referral_with_default_verifier(
            &self.input(),
            &ReferralOptions {
                now: seconds(self.now),
                trusted_key_ids: &self.trusted,
                audiences: &audiences,
                require_audience: self.require_audience,
                seen: self.seen.as_deref(),
                revocations: None,
            },
        )
    }

    fn describe(&self) -> Value {
        let expected = match (
            self.expected,
            serde_json::from_str::<Referral>(&self.referral_json),
        ) {
            (Ok(()), Ok(referral)) => {
                let preimage = build_referral_preimage(&referral);
                json!({"valid": true, "preimage_utf8": preimage,
                    "signed_sha256": sha256_hex(preimage.as_bytes())})
            }
            (Err(code), _) => json!({"valid": false, "error": code}),
            (Ok(()), Err(_)) => unreachable!("a valid case parses"),
        };
        json!({
            "id": self.id,
            "description": self.description,
            "requires_feature": if self.requires_pq { PQ.into() } else { Value::Null },
            "referral_json": self.referral_json,
            "referral_json_suffix_spaces": self.suffix_spaces,
            "options": {
                "now": self.now,
                "trusted_key_ids": self.trusted,
                "audiences": self.audiences,
                "require_audience": self.require_audience,
                "seen_ledger_json": self.seen,
            },
            "expected": expected,
        })
    }
}

/// Every case that needs only Ed25519: the refusals all use it, so they run in every build.
fn ed25519_cases(keys: &mut Map<String, Value>) -> Vec<Case> {
    let mut key = |name: &str| {
        let (key, described) = test_key(name, SealAlgorithm::Ed25519);
        keys.insert(name.to_owned(), described);
        key
    };
    let (referrer, other) = (key("referrer_b"), key("other"));
    let plain = issue(&draft(), &referrer);
    let bound = issue(&with(draft(), "audience", AUDIENCE.into()), &referrer);
    let by_other = issue(&draft(), &other);
    let padding = MAX_REFERRAL_BYTES - plain.len();
    let entry = |file: &str| {
        let referral = parse_referral(file).unwrap();
        SeenEntry {
            referrer_key_id: referral.referrer_key_id.clone(),
            referral_id: referral.referral_id.clone(),
            signed_sha256: sha256_hex(build_referral_preimage(&referral).as_bytes()),
            expires_at: referral.expires_at,
        }
    };
    let flipped = {
        let referral = parse_referral(&plain).unwrap();
        let mut bytes = agentciv_archive::decode_base64_canonical(&referral.signature_b64).unwrap();
        bytes[10] ^= 0x01;
        altered(
            &plain,
            "signature_b64",
            agentciv_archive::encode_base64(&bytes).into(),
        )
    };
    let swapped_key = {
        let theirs = parse_referral(&by_other).unwrap();
        let file = altered(
            &plain,
            "referrer_pubkey_b64",
            theirs.referrer_pubkey_b64.into(),
        );
        altered(&file, "referrer_key_id", theirs.referrer_key_id.into())
    };
    let not_a_point = {
        let bytes = (0..=255_u8)
            .map(|byte| [byte; 32])
            .find(|bytes| ed25519_dalek::VerifyingKey::from_bytes(bytes).is_err())
            .unwrap();
        let key_id = agentciv_archive::compute_key_id(SealAlgorithm::Ed25519, &bytes);
        let file = altered(
            &plain,
            "referrer_pubkey_b64",
            agentciv_archive::encode_base64(&bytes).into(),
        );
        altered(&file, "referrer_key_id", key_id.into())
    };
    let new = |id, description, file: &str| Case::new(id, description, file, &referrer);
    let mut cases = vec![
        new("valid-ed25519", "no audience: the 12-line agentciv-peer-referral-v1 preimage", &plain),
        new("valid-ed25519-audience", "names an audience the caller answers to: the 13-line agentciv-peer-referral-v2 preimage", &bound)
            .audience("https://reader.example.org").audience(AUDIENCE),
        new("valid-unsigned-summary-changed", "summary is not signed, so changing it is not detected; the report names it under unsigned_fields",
            &altered(&plain, "summary", "Changed after signing.".into())),
        new("valid-one-second-before-expiry", "accepted until the second before expires_at", &plain)
            .at("2026-12-07T23:59:59Z"),
        new("valid-issued-within-skew", "issued_at up to 300 seconds ahead of the verifier clock is accepted", &plain)
            .at("2026-11-30T23:55:00Z"),
        new("valid-seen-other-referral", "the caller's ledger holds a different referral", &plain)
            .seen(ledger(&[SeenEntry {
                referral_id: "00000000-0000-4000-8000-000000000000".to_owned(),
                ..entry(&plain)
            }])),
        new("wrong-key-not-pinned", "validly signed by a key the caller did not pin", &by_other)
            .fails("untrusted_referrer"),
        new("wrong-key-signature-from-another-key", "names the other key's public key and key id but carries the referrer's signature", &swapped_key)
            .fails("cryptographic_verification_failed"),
        new("expired-at-expires-at", "expires_at is exclusive: refused from that second on", &plain)
            .at(EXPIRES_AT).fails("expired"),
        new("expired-long-after", "refused after expiry", &plain)
            .at("2027-01-01T00:00:00Z").fails("expired"),
        new("not-yet-valid", "issued_at more than 300 seconds ahead of the verifier clock", &plain)
            .at("2026-11-30T23:54:59Z").fails("not_yet_valid"),
        new("wrong-audience", "addressed to a name the caller does not answer to", &bound)
            .audience("civ:someone-else.01").fails("referral_audience_mismatch"),
        new("audience-caller-names-none", "addressed to an audience while the caller states none", &bound)
            .fails("referral_audience_mismatch"),
        new("audience-removed", "the audience member was removed after signing, so the v1 preimage does not match the v2 signature",
            &altered(&bound, "audience", Value::Null)).audience(AUDIENCE)
            .fails("cryptographic_verification_failed"),
        new("audience-added", "an audience was added to a referral signed without one",
            &altered(&plain, "audience", AUDIENCE.into())).audience(AUDIENCE)
            .fails("cryptographic_verification_failed"),
        new("audience-changed", "the audience was changed after signing",
            &altered(&bound, "audience", "civ:someone-else.01".into())).audience("civ:someone-else.01")
            .fails("cryptographic_verification_failed"),
        new("altered-endpoint-url", "a signed member was changed after signing",
            &altered(&plain, "endpoint_url", "https://elsewhere.example.net/worlds/x".into()))
            .fails("cryptographic_verification_failed"),
        new("altered-expires-at", "the expiry was extended after signing",
            &altered(&plain, "expires_at", "2026-12-20T00:00:00Z".into()))
            .fails("cryptographic_verification_failed"),
        new("altered-signature-bit", "one signature bit flipped", &flipped)
            .fails("cryptographic_verification_failed"),
        new("key-id-mismatch", "referrer_key_id does not match the carried public key",
            &altered(&plain, "referrer_key_id", "0".repeat(64).into())).fails("key_id_mismatch"),
        new("pubkey-wrong-length", "a 31-byte Ed25519 public key",
            &altered(&plain, "referrer_pubkey_b64", agentciv_archive::encode_base64(&[7; 31]).into()))
            .fails("invalid_pubkey_length"),
        new("pubkey-not-a-curve-point", "32 bytes that do not decode as an Ed25519 public key", &not_a_point)
            .fails("malformed_public_key"),
        new("signature-wrong-length", "a 63-byte Ed25519 signature",
            &altered(&plain, "signature_b64", agentciv_archive::encode_base64(&[7; 63]).into()))
            .fails("invalid_signature_length"),
        new("signature-non-canonical-base64", "base64 with non-zero trailing bits",
            &altered(&plain, "signature_b64", ("AAAA".repeat(21) + "AAB=").into()))
            .fails("invalid_base64"),
        new("unknown-algorithm", "an alg value outside the contract",
            &plain.replace("\"alg\": \"ed25519\"", "\"alg\": \"rsa-pss-sha256\""))
            .fails("referral_unknown_algorithm"),
        new("unknown-algorithm-slh-dsa", "a seal algorithm that is not a referral algorithm",
            &plain.replace("\"alg\": \"ed25519\"", "\"alg\": \"slh-dsa-sha2-128s\""))
            .fails("referral_unknown_algorithm"),
        new("duplicate-member", "endpoint_url appears twice; the first copy is the signed one",
            &plain.replace("  \"retention_seconds\"", "  \"endpoint_url\": \"https://commons.example.org/worlds/example-commons\",\n  \"retention_seconds\""))
            .fails("referral_duplicate_member"),
        new("invalid-json", "truncated document", &plain[..plain.len() - 3])
            .fails("invalid_json"),
        new("unexpected-member", "a member the schema does not define",
            &plain.replace("  \"retention_seconds\"", "  \"reputation\": 5,\n  \"retention_seconds\""))
            .fails("invalid_referral_schema"),
        new("retention-not-an-integer", "retention_seconds written as 604800.5",
            &plain.replace("604800", "604800.5")).fails("invalid_referral_schema"),
        new("validity-window-inverted", "expires_at is not after issued_at",
            &altered(&plain, "expires_at", ISSUED_AT.into())).fails("invalid_validity_window"),
        new("validity-window-too-long", "more than 30 days between issued_at and expires_at",
            &altered(&plain, "expires_at", "2026-12-31T00:00:01Z".into()))
            .fails("validity_window_too_long"),
        new("timestamp-not-a-date", "February 30 passes the schema pattern but is not a date",
            &altered(&plain, "expires_at", "2026-02-30T00:00:00Z".into()))
            .fails("invalid_referral_schema"),
        new("replayed", "the caller's ledger already holds this exact referral", &plain)
            .seen(ledger(&[entry(&plain)])).fails("referral_replayed"),
        new("referral-id-reused", "the caller's ledger holds the same referrer and referral_id over different signed content", &bound)
            .audience(AUDIENCE).seen(ledger(&[entry(&plain)])).fails("referral_id_reused"),
        new("seen-ledger-invalid", "the caller's ledger has an unknown version", &plain)
            .seen(json!({"ledger_version": "other", "entries": []}).to_string())
            .fails("invalid_seen_ledger"),
    ];
    let mut at_cap = new(
        "valid-exactly-at-byte-cap",
        "padded with spaces to exactly 32768 bytes",
        &plain,
    );
    at_cap.suffix_spaces = padding;
    let mut oversize =
        new("oversize", "one byte over the 32768-byte cap", &plain).fails("referral_too_large");
    oversize.suffix_spaces = padding + 1;
    let mut unbound = new(
        "audience-required-but-absent",
        "the caller accepts only referrals addressed to it",
        &plain,
    )
    .audience(AUDIENCE)
    .fails("referral_audience_missing");
    unbound.require_audience = true;
    let mut unpinned = new(
        "no-pinned-key",
        "the caller supplied no pinned key id",
        &plain,
    )
    .fails("referral_pin_required");
    unpinned.trusted.clear();
    cases.extend([at_cap, oversize, unbound, unpinned]);
    cases
}

#[cfg(feature = "pq-seal")]
fn pq_cases(keys: &mut Map<String, Value>) -> Vec<Case> {
    let mut cases = Vec::new();
    for (id, description, name, alg) in [
        (
            "valid-composite",
            "the recommended ed25519+ml-dsa-65 key, with an audience",
            "referrer_a",
            SealAlgorithm::Ed25519MlDsa65,
        ),
        (
            "valid-ml-dsa-65",
            "an ml-dsa-65 key, without an audience",
            "referrer_c",
            SealAlgorithm::MlDsa65,
        ),
    ] {
        let (key, described) = test_key(name, alg);
        keys.insert(name.to_owned(), described);
        let mut case = if alg == SealAlgorithm::MlDsa65 {
            Case::new(id, description, &issue(&draft(), &key), &key)
        } else {
            let draft = with(draft(), "audience", AUDIENCE.into());
            Case::new(id, description, &issue(&draft, &key), &key).audience(AUDIENCE)
        };
        case.requires_pq = true;
        cases.push(case);
    }
    cases
}

#[cfg(feature = "pq-seal")]
fn generated() -> Value {
    let mut keys = Map::new();
    let mut cases = pq_cases(&mut keys);
    cases.extend(ed25519_cases(&mut keys));
    json!({
        "format": FORMAT,
        "contract": "docs/DISCOVERY_AND_REFERRALS.md",
        "note": "Generated and checked by tools/agentciv-archive/tests/referral.rs. Regenerate with AGENTCIV_WRITE_PEER_REFERRAL_VECTORS=1 cargo test -p agentciv-archive --features pq-seal --test referral. Keys are public test keys derived from fixed labels; never use them for a real referral. Ed25519 and ML-DSA-65 signing are deterministic (ML-DSA-65 with rnd = 32 zero bytes), so every byte regenerates. Each case's input is referral_json followed by referral_json_suffix_spaces ASCII spaces. All example origins and world ids are synthetic.",
        "keys": keys,
        "cases": cases.iter().map(Case::describe).collect::<Vec<_>>(),
    })
}

fn recorded() -> Value {
    serde_json::from_str(VECTORS).unwrap()
}

fn strings(value: &Value) -> Vec<String> {
    value
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item.as_str().unwrap().to_owned())
        .collect()
}

#[test]
fn every_ed25519_case_behaves_as_built() {
    for case in ed25519_cases(&mut Map::new()) {
        assert_eq!(
            case.run().map(|_| ()).map_err(ReferralError::code),
            case.expected,
            "{}",
            case.id
        );
    }
}

#[cfg(feature = "pq-seal")]
#[test]
fn recorded_vectors_regenerate_byte_for_byte() {
    let mut text = serde_json::to_string_pretty(&generated()).unwrap();
    text.push('\n');
    if std::env::var_os("AGENTCIV_WRITE_PEER_REFERRAL_VECTORS").is_some() {
        fs::write(VECTORS_PATH, &text).unwrap();
    }
    assert_eq!(fs::read_to_string(VECTORS_PATH).unwrap(), text);
}

#[cfg(not(feature = "pq-seal"))]
#[test]
fn recorded_ed25519_vectors_regenerate_without_pq_seal() {
    let recorded = recorded();
    let built = ed25519_cases(&mut Map::new());
    let recorded_ed: Vec<&Value> = recorded["cases"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|case| case["requires_feature"].is_null())
        .collect();
    assert_eq!(recorded_ed.len(), built.len());
    for (recorded, built) in recorded_ed.iter().zip(&built) {
        assert_eq!(**recorded, built.describe(), "{}", built.id);
    }
}

#[test]
fn recorded_vectors_verify_as_recorded() {
    let vectors = recorded();
    assert_eq!(vectors["format"], FORMAT);
    let cases = vectors["cases"].as_array().unwrap();
    let mut codes = std::collections::BTreeSet::new();
    for case in cases {
        let id = case["id"].as_str().unwrap();
        let input = format!(
            "{}{}",
            case["referral_json"].as_str().unwrap(),
            " ".repeat(
                usize::try_from(case["referral_json_suffix_spaces"].as_u64().unwrap()).unwrap()
            )
        );
        let options = &case["options"];
        let (trusted, audiences) = (
            strings(&options["trusted_key_ids"]),
            strings(&options["audiences"]),
        );
        let result = verify_referral(
            &input,
            &ReferralOptions {
                now: seconds(options["now"].as_str().unwrap()),
                trusted_key_ids: &trusted,
                audiences: &audiences,
                require_audience: options["require_audience"].as_bool().unwrap(),
                seen: options["seen_ledger_json"].as_str(),
                revocations: None,
            },
            &DefaultSealVerifier,
        );
        let expected = &case["expected"];
        if !case["requires_feature"].is_null() && !PQ_SEAL_ENABLED {
            assert_eq!(result.unwrap_err().code(), "unsupported_algorithm", "{id}");
        } else if expected["valid"] == true {
            let report = result.unwrap_or_else(|error| panic!("{id}: {error}"));
            assert_eq!(report.signed_sha256, expected["signed_sha256"], "{id}");
            let preimage = expected["preimage_utf8"].as_str().unwrap();
            assert_eq!(
                sha256_hex(preimage.as_bytes()),
                report.signed_sha256,
                "{id}"
            );
            let lines = preimage.matches('\n').count();
            match report.audience {
                Some(audience) => {
                    assert_eq!(
                        (lines, report.preimage_version.as_str()),
                        (13, REFERRAL_PREIMAGE_V2)
                    );
                    assert!(preimage.ends_with(&format!("\n{audience}\n")), "{id}");
                    assert!(report.audience_bound);
                }
                None => {
                    assert_eq!(
                        (lines, report.preimage_version.as_str()),
                        (12, REFERRAL_PREIMAGE_V1)
                    );
                    assert!(!report.audience_bound);
                }
            }
            assert!(
                report.valid && report.signer_pinned && report.cryptographic_signature_verified
            );
            assert!(
                !(report.referral_is_endorsement
                    || report.access_granted
                    || report.identity_established
                    || report.authority_transferred
                    || report.endpoint_contacted)
            );
            assert_eq!(report.content_trust, "untrusted_peer_referral");
            assert_eq!(report.outside_systems, "not_granted");
            assert_eq!(
                report.replay_checked,
                !options["seen_ledger_json"].is_null()
            );
        } else {
            let code = expected["error"].as_str().unwrap();
            assert_eq!(result.unwrap_err().code(), code, "{id}");
            codes.insert(code.to_owned());
        }
    }
    // Every refusal the contract names has at least one recorded case.
    for code in [
        "referral_too_large",
        "invalid_json",
        "referral_duplicate_member",
        "referral_unknown_algorithm",
        "invalid_referral_schema",
        "invalid_validity_window",
        "validity_window_too_long",
        "invalid_base64",
        "invalid_pubkey_length",
        "invalid_signature_length",
        "key_id_mismatch",
        "malformed_public_key",
        "cryptographic_verification_failed",
        "referral_pin_required",
        "untrusted_referrer",
        "referral_audience_mismatch",
        "referral_audience_missing",
        "not_yet_valid",
        "expired",
        "invalid_seen_ledger",
        "referral_replayed",
        "referral_id_reused",
    ] {
        assert!(codes.contains(code), "no recorded case refuses with {code}");
    }
}

#[test]
fn the_unsigned_summary_case_reports_which_members_no_signature_covers() {
    let referrer = ed25519("referrer_b");
    let full = with(
        with(draft(), "steward_note", "Quiet hours apply.".into()),
        "copying_terms",
        "Ask first.".into(),
    );
    let report = sign_referral(&full.to_string(), &referrer, &deterministic(NOW))
        .unwrap()
        .report;
    assert_eq!(
        report.unsigned_fields,
        ["summary", "steward_note", "copying_terms"]
    );
    let mut bare = draft();
    bare.as_object_mut().unwrap().remove("summary");
    let report = sign_referral(&bare.to_string(), &referrer, &deterministic(NOW))
        .unwrap()
        .report;
    assert!(report.unsigned_fields.is_empty());
    assert_eq!(
        report.verification_scope,
        "signature_pin_audience_expiry_and_reuse"
    );
    assert_eq!(report.pq_seal_feature_enabled, PQ_SEAL_ENABLED);
}

#[test]
fn the_shared_v1_preimage_vector_and_schema_fixtures_agree_with_this_reader() {
    let vectors: Value = serde_json::from_str(PREIMAGE_VECTORS).unwrap();
    let vector = &vectors["peer_referral_v1"];
    let referral = parse_referral(&vector["referral"].to_string()).unwrap();
    assert_eq!(
        build_referral_preimage(&referral),
        vector["expected_preimage_utf8"].as_str().unwrap()
    );

    // The schema fixture carries placeholder signature bytes: well formed, and refused.
    let fixture = parse_referral(FIXTURE).unwrap();
    let pinned = [fixture.referrer_key_id];
    let options = ReferralOptions {
        now: seconds(NOW),
        trusted_key_ids: &pinned,
        ..Default::default()
    };
    assert!(matches!(
        verify_referral_with_default_verifier(FIXTURE, &options),
        Err(ReferralError::Signature(_))
    ));

    let mut checked = 0;
    for entry in fs::read_dir(INVALID_DIR).unwrap() {
        let path = entry.unwrap().path();
        let text = fs::read_to_string(&path).unwrap();
        assert_eq!(
            parse_referral(&text),
            Err(ReferralError::InvalidSchema),
            "{}",
            path.display()
        );
        checked += 1;
    }
    assert_eq!(checked, 9);
}

#[test]
fn a_signature_under_one_preimage_version_never_verifies_under_the_other() {
    // A referrer who signs "v1 lines plus one more" cannot have that read as an audience, and
    // the reverse: the version line differs, so the bytes differ from the first line on.
    let referrer = ed25519("referrer_b");
    let plain = parse_referral(&issue(&draft(), &referrer)).unwrap();
    let bound = Referral {
        audience: Some(AUDIENCE.to_owned()),
        ..plain.clone()
    };
    let (v1, v2) = (
        build_referral_preimage(&plain),
        build_referral_preimage(&bound),
    );
    assert!(
        v1.starts_with("agentciv-peer-referral-v1\n")
            && v2.starts_with("agentciv-peer-referral-v2\n")
    );
    assert_eq!(
        v2.strip_prefix(REFERRAL_PREIMAGE_V2),
        Some(
            format!(
                "{}{AUDIENCE}\n",
                v1.strip_prefix(REFERRAL_PREIMAGE_V1).unwrap()
            )
            .as_str()
        )
    );
}

#[test]
fn a_custom_verifier_is_asked_about_exactly_the_preimage_and_its_refusal_is_reported() {
    struct Refuse;
    impl agentciv_archive::SealVerifier for Refuse {
        fn verify(&self, _: SealAlgorithm, _: &[u8], _: &[u8], _: &[u8]) -> Result<(), SealError> {
            Err(SealError::UnsupportedAlgorithm)
        }
    }
    let referrer = ed25519("referrer_b");
    let pinned = [referrer.key_id().to_owned()];
    let options = ReferralOptions {
        now: seconds(NOW),
        trusted_key_ids: &pinned,
        ..Default::default()
    };
    let error = verify_referral(&issue(&draft(), &referrer), &options, &Refuse).unwrap_err();
    assert_eq!(
        error,
        ReferralError::Signature(SealError::UnsupportedAlgorithm)
    );
    assert_eq!(error.to_string(), "unsupported_algorithm");
}

#[test]
fn issuing_refuses_bad_drafts_and_keys_and_returns_nothing() {
    let referrer = ed25519("referrer_b");
    let refused = |draft: &str, now: &str| {
        sign_referral(draft, &referrer, &deterministic(now))
            .unwrap_err()
            .code()
    };
    let text = draft().to_string();
    assert_eq!(refused(&text, "2026-12-08T00:00:00Z"), "expired");
    assert_eq!(refused(&text, "2026-11-30T00:00:00Z"), "not_yet_valid");
    assert_eq!(refused("[]", NOW), "invalid_referral_draft");
    assert_eq!(refused("{", NOW), "invalid_json");
    assert_eq!(
        refused(&format!("{text}{}", " ".repeat(MAX_REFERRAL_BYTES)), NOW),
        "referral_too_large"
    );
    assert_eq!(
        refused(&text.replacen('{', "{\"world_id\":\"civ:a\",", 1), NOW),
        "referral_duplicate_member"
    );
    for (member, value) in [
        ("alg", json!("ed25519")),
        ("referrer_key_id", json!("0".repeat(64))),
        ("referrer_pubkey_b64", json!("AAAA")),
        ("signature_b64", json!("AAAA")),
        ("reputation", json!(5)),
        ("retention_seconds", json!(604_800.5)),
    ] {
        assert_eq!(
            refused(&with(draft(), member, value).to_string(), NOW),
            "invalid_referral_draft",
            "{member}"
        );
    }
    for (member, value, code) in [
        ("world_id", json!("not-a-world"), "invalid_referral_schema"),
        (
            "endpoint_url",
            json!("http://commons.example.org/x"),
            "invalid_referral_schema",
        ),
        ("content_trust", json!("trusted"), "invalid_referral_schema"),
        (
            "outside_systems",
            json!("granted"),
            "invalid_referral_schema",
        ),
        ("audience", json!("two words"), "invalid_referral_schema"),
        ("audience", json!("line\nbreak"), "invalid_referral_schema"),
        ("retention_seconds", json!(59), "invalid_referral_schema"),
        (
            "expires_at",
            json!("2027-01-01T00:00:00Z"),
            "validity_window_too_long",
        ),
        ("expires_at", json!(ISSUED_AT), "invalid_validity_window"),
    ] {
        assert_eq!(
            refused(&with(draft(), member, value).to_string(), NOW),
            code,
            "{member}"
        );
    }
    assert!(referral_algorithm_allowed(SealAlgorithm::Ed25519MlDsa65));
    assert!(referral_algorithm_allowed(SealAlgorithm::MlDsa65));
    assert!(!referral_algorithm_allowed(SealAlgorithm::SlhDsaSha2_128s));
    let error = ReferralIssueError::KeyAlgorithmNotAllowed;
    assert_eq!(error.to_string(), "referral_key_algorithm_not_allowed");
    assert_eq!(
        ReferralIssueError::Signing(agentciv_archive::IssueError::RandomnessUnavailable).code(),
        "randomness_unavailable"
    );
}

#[cfg(feature = "pq-seal")]
#[test]
fn issuing_refuses_an_slh_dsa_key_and_hedged_post_quantum_referrals_verify() {
    // A throwaway in-memory key: it is never written anywhere.
    let slh = SealKey::generate(SealAlgorithm::SlhDsaSha2_128s, CREATED_AT).unwrap();
    let options = deterministic(NOW);
    assert_eq!(
        sign_referral(&draft().to_string(), &slh, &options).unwrap_err(),
        ReferralIssueError::KeyAlgorithmNotAllowed
    );
    for alg in [SealAlgorithm::Ed25519MlDsa65, SealAlgorithm::MlDsa65] {
        let (key, _) = test_key("hedged", alg);
        let hedged = SignReferralOptions {
            now: seconds(NOW),
            randomness: MlDsaRandomness::Hedged,
        };
        let issued = sign_referral(&draft().to_string(), &key, &hedged).unwrap();
        assert_eq!(issued.report.alg, alg);
        assert_ne!(
            issued.file,
            issue(&draft(), &key),
            "hedged signatures differ from deterministic ones"
        );
    }
}

#[test]
fn the_seen_ledger_records_prunes_bounds_and_refuses_malformed_input() {
    let referrer = ed25519("referrer_b");
    let pinned = [referrer.key_id().to_owned()];
    let file = issue(&draft(), &referrer);
    let verify = |seen: Option<&str>, now: &str| {
        let options = ReferralOptions {
            now: seconds(now),
            trusted_key_ids: &pinned,
            seen,
            ..Default::default()
        };
        verify_referral_with_default_verifier(&file, &options)
    };
    let first = verify(None, NOW).unwrap();
    assert!(!first.replay_checked);
    let ledger_one = record_seen(None, &first.seen_entry, seconds(NOW)).unwrap();
    assert_eq!(
        verify(Some(&ledger_one), NOW).unwrap_err(),
        ReferralError::Replayed
    );
    // Recording the same entry twice keeps one copy.
    let again = record_seen(Some(&ledger_one), &first.seen_entry, seconds(NOW)).unwrap();
    assert_eq!(again, ledger_one);

    // An entry that has expired is dropped when the ledger is next written.
    let old = SeenEntry {
        referrer_key_id: "a".repeat(64),
        referral_id: "11111111-1111-4111-8111-111111111111".to_owned(),
        signed_sha256: "b".repeat(64),
        expires_at: NOW.to_owned(),
    };
    let live = SeenEntry {
        expires_at: "2026-12-02T00:00:01Z".to_owned(),
        ..old.clone()
    };
    let pruned = record_seen(
        Some(&ledger(&[old, live.clone()])),
        &first.seen_entry,
        seconds(NOW),
    )
    .unwrap();
    assert_eq!(
        parse_seen_ledger(&pruned).unwrap().entries,
        [live.clone(), first.seen_entry.clone()]
    );

    // A full ledger refuses to record instead of forgetting an unexpired entry.
    let many: Vec<SeenEntry> = (0..MAX_SEEN_ENTRIES)
        .map(|index| SeenEntry {
            referral_id: format!("11111111-1111-4111-8111-{index:012x}"),
            ..live.clone()
        })
        .collect();
    let full = ledger(&many);
    assert!(full.len() <= MAX_SEEN_LEDGER_BYTES);
    assert_eq!(
        verify(Some(&full), NOW).unwrap().seen_entry,
        first.seen_entry
    );
    assert_eq!(
        record_seen(Some(&full), &first.seen_entry, seconds(NOW)),
        Err(ReferralError::SeenLedgerFull)
    );
    // Once those entries expire the same ledger accepts a new one.
    assert!(
        record_seen(
            Some(&full),
            &first.seen_entry,
            seconds("2026-12-03T00:00:00Z")
        )
        .is_ok()
    );

    let entry = serde_json::to_value(&live).unwrap();
    let bad = |entries: Value| {
        json!({"ledger_version": SEEN_LEDGER_VERSION, "entries": entries}).to_string()
    };
    let mut one_too_many = many;
    one_too_many.push(live.clone());
    for (name, text) in [
        ("not json", "{".to_owned()),
        (
            "duplicate member",
            format!(
                "{{\"entries\":[],\"entries\":[],\"ledger_version\":\"{SEEN_LEDGER_VERSION}\"}}"
            ),
        ),
        (
            "unknown member",
            json!({"ledger_version": SEEN_LEDGER_VERSION, "entries": [], "score": 1}).to_string(),
        ),
        (
            "unknown version",
            json!({"ledger_version": "agentciv-referral-seen/9", "entries": []}).to_string(),
        ),
        ("too many entries", ledger(&one_too_many)),
        (
            "too large",
            format!("{}{}", ledger(&[]), " ".repeat(MAX_SEEN_LEDGER_BYTES)),
        ),
        (
            "key id not hex",
            bad(json!([with(
                entry.clone(),
                "referrer_key_id",
                "Z".repeat(64).into()
            )])),
        ),
        (
            "digest too short",
            bad(json!([with(entry.clone(), "signed_sha256", "ab".into())])),
        ),
        (
            "referral id shape",
            bad(json!([with(
                entry.clone(),
                "referral_id",
                "x".repeat(36).into()
            )])),
        ),
        (
            "referral id length",
            bad(json!([with(entry.clone(), "referral_id", "abc".into())])),
        ),
        (
            "expiry not a time",
            bad(json!([with(entry.clone(), "expires_at", "soon".into())])),
        ),
        (
            "entry extra member",
            bad(json!([with(entry.clone(), "uses", 2.into())])),
        ),
    ] {
        assert_eq!(
            parse_seen_ledger(&text),
            Err(ReferralError::InvalidSeenLedger),
            "{name}"
        );
        assert_eq!(
            verify(Some(&text), NOW).unwrap_err().code(),
            "invalid_seen_ledger",
            "{name}"
        );
        assert_eq!(
            record_seen(Some(&text), &live, seconds(NOW))
                .unwrap_err()
                .code(),
            "invalid_seen_ledger",
            "{name}"
        );
    }
    assert_eq!(ReferralError::SeenLedgerFull.code(), "seen_ledger_full");
    assert_eq!(ReferralError::InvalidTimestamp.code(), "invalid_timestamp");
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

fn fails_with(output: &Output, code: &str) {
    assert!(!output.status.success());
    assert!(output.stdout.is_empty());
    assert_eq!(String::from_utf8_lossy(&output.stderr).trim_end(), code);
}

fn refused_with(output: &Output, code: &str) {
    assert!(!output.status.success(), "{code}");
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["valid"], false);
    assert_eq!(report["error"], code);
    assert_eq!(report["content_trust"], "untrusted_peer_referral");
    for claim in [
        "referral_is_endorsement",
        "access_granted",
        "identity_established",
        "authority_transferred",
        "endpoint_contacted",
    ] {
        assert_eq!(report[claim], false, "{claim}");
    }
}

fn accepted(output: &Output) -> Value {
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

struct Workspace {
    dir: tempfile::TempDir,
}

impl Workspace {
    fn new() -> Self {
        Self {
            dir: tempfile::tempdir().unwrap(),
        }
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    fn text(&self, name: &str) -> String {
        self.path(name).to_str().unwrap().to_owned()
    }

    fn write(&self, name: &str, contents: &str) -> String {
        fs::write(self.path(name), contents).unwrap();
        self.text(name)
    }

    fn key(&self, name: &str, key: &SealKey) -> String {
        write_new(&self.path(name), key.to_key_file().as_bytes(), true).unwrap();
        self.text(name)
    }
}

fn exists(path: &str) -> bool {
    Path::new(path).exists()
}

#[test]
fn the_commands_issue_verify_and_refuse_reuse_end_to_end() {
    let ws = Workspace::new();
    let referrer = ed25519("cli referrer");
    let (key, key_id) = (
        ws.key("referrer.key", &referrer),
        referrer.key_id().to_owned(),
    );
    let draft_path = ws.write(
        "draft.json",
        &with(draft(), "audience", AUDIENCE.into()).to_string(),
    );
    let out = ws.text("referral.json");

    let report = accepted(&cli(&[
        "sign-referral",
        &draft_path,
        &key,
        "--out",
        &out,
        "--now",
        NOW,
    ]));
    assert_eq!(report["issued"], true);
    assert_eq!(report["self_verified"], true);
    assert_eq!(report["written"], out.as_str());
    assert_eq!(report["referrer_key_id"], key_id.as_str());
    assert_eq!(report["preimage_version"], REFERRAL_PREIMAGE_V2);
    assert_eq!(report["authority_transferred"], false);
    let issued = fs::read_to_string(&out).unwrap();
    assert!(!issued.contains("private"));
    assert_eq!(
        parse_referral(&issued).unwrap().audience.as_deref(),
        Some(AUDIENCE)
    );
    // An existing output is never replaced.
    fails_with(
        &cli(&[
            "sign-referral",
            &draft_path,
            &key,
            "--out",
            &out,
            "--now",
            NOW,
        ]),
        "output_exists",
    );

    let base = [
        "verify-referral",
        out.as_str(),
        "--now",
        NOW,
        "--trusted-key-id",
        key_id.as_str(),
    ];
    let verify = |extra: &[&str]| cli(&[&base[..], extra].concat());
    let ledger_one = ws.text("seen-1.json");
    let report = accepted(&verify(&[
        "--audience",
        AUDIENCE,
        "--require-audience",
        "--seen-out",
        &ledger_one,
    ]));
    assert_eq!(report["valid"], true);
    assert_eq!(report["audience_bound"], true);
    assert_eq!(report["replay_checked"], false);
    assert_eq!(report["access_granted"], false);
    assert_eq!(report["identity_established"], false);
    assert_eq!(report["seen_ledger_written"], ledger_one.as_str());
    assert_eq!(
        parse_seen_ledger(&fs::read_to_string(&ledger_one).unwrap())
            .unwrap()
            .entries
            .len(),
        1
    );

    // The second presentation is refused, and no second ledger is written.
    let ledger_two = ws.text("seen-2.json");
    refused_with(
        &verify(&[
            "--audience",
            AUDIENCE,
            "--seen",
            &ledger_one,
            "--seen-out",
            &ledger_two,
        ]),
        "referral_replayed",
    );
    assert!(!exists(&ledger_two));

    refused_with(
        &verify(&["--audience", "civ:someone-else.01"]),
        "referral_audience_mismatch",
    );
    refused_with(&verify(&[]), "referral_audience_mismatch");
    let other = ed25519("cli other").key_id().to_owned();
    refused_with(
        &cli(&[
            "verify-referral",
            &out,
            "--now",
            NOW,
            "--trusted-key-id",
            &other,
            "--audience",
            AUDIENCE,
        ]),
        "untrusted_referrer",
    );
    refused_with(
        &cli(&[
            "verify-referral",
            &out,
            "--now",
            EXPIRES_AT,
            "--trusted-key-id",
            &key_id,
            "--audience",
            AUDIENCE,
        ]),
        "expired",
    );
    let tampered = ws.write(
        "tampered.json",
        &issued.replace("example-commons.01", "example-commons.02"),
    );
    refused_with(
        &cli(&[
            "verify-referral",
            &tampered,
            "--now",
            NOW,
            "--trusted-key-id",
            &key_id,
            "--audience",
            AUDIENCE,
        ]),
        "cryptographic_verification_failed",
    );
    let large = ws.write(
        "large.json",
        &format!("{issued}{}", " ".repeat(MAX_REFERRAL_BYTES)),
    );
    refused_with(
        &cli(&[
            "verify-referral",
            &large,
            "--now",
            NOW,
            "--trusted-key-id",
            &key_id,
        ]),
        "referral_too_large",
    );
}

/// The machine's clock, for the two tests that leave out `--now`.
fn now_unix() -> i64 {
    i64::try_from(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs(),
    )
    .unwrap()
}

#[test]
fn the_verify_command_reports_input_errors_without_a_report() {
    let ws = Workspace::new();
    let referrer = ed25519("cli referrer");
    let key_id = referrer.key_id().to_owned();
    let file = ws.write("referral.json", &issue(&draft(), &referrer));
    let pin = ["--trusted-key-id", key_id.as_str()];
    let run = |extra: &[&str]| {
        cli(&[&["verify-referral", file.as_str(), "--now", NOW][..], extra].concat())
    };

    // The system clock path: this 2026 referral is outside its window whenever the test runs
    // after 2026-12-08 or before 2026-11-30, and inside it otherwise.
    let clock = cli(&["verify-referral", &file, pin[0], pin[1]]);
    let report: Value = serde_json::from_slice(&clock.stdout).unwrap();
    let now = now_unix();
    let expected = if now >= seconds(EXPIRES_AT) {
        json!("expired")
    } else if now < seconds(ISSUED_AT) - 300 {
        json!("not_yet_valid")
    } else {
        Value::Null
    };
    assert_eq!(
        report.get("error").cloned().unwrap_or(Value::Null),
        expected
    );

    fails_with(&run(&[]), "referral_pin_required");
    fails_with(&run(&["--trusted-key-id", "abc"]), "invalid_trusted_key_id");
    fails_with(
        &run(&[pin[0], pin[1], "--audience", "two words"]),
        "invalid_audience",
    );
    fails_with(
        &run(&[pin[0], pin[1], "--audience", ""]),
        "invalid_audience",
    );
    fails_with(
        &cli(&[
            "verify-referral",
            &file,
            pin[0],
            pin[1],
            "--now",
            "yesterday",
        ]),
        "invalid_evaluation_time",
    );
    let many_pins: Vec<&str> = (0..17).flat_map(|_| pin).collect();
    fails_with(&run(&many_pins), "too_many_trusted_key_ids");
    let many_names: Vec<&str> = pin
        .into_iter()
        .chain((0..9).flat_map(|_| ["--audience", "a"]))
        .collect();
    fails_with(&run(&many_names), "too_many_audiences");
    fails_with(
        &run(&[pin[0], pin[1], "--seen", &ws.text("absent.json")]),
        "invalid_seen_ledger",
    );
    let huge = ws.write("huge.json", &" ".repeat(MAX_SEEN_LEDGER_BYTES + 1));
    fails_with(
        &run(&[pin[0], pin[1], "--seen", &huge]),
        "invalid_seen_ledger",
    );
    fails_with(
        &run(&[pin[0], pin[1], "--seen-out", &file]),
        "output_exists",
    );
    fails_with(
        &cli(&["verify-referral", &ws.text("absent.json"), pin[0], pin[1]]),
        "input_unreadable",
    );
    let binary = ws.path("binary.json");
    fs::write(&binary, [0xff, 0xfe]).unwrap();
    fails_with(
        &cli(&["verify-referral", binary.to_str().unwrap(), pin[0], pin[1]]),
        "invalid_utf8",
    );

    // A ledger that parses but is malformed is a refusal, and a full one records nothing.
    let bad = ws.write("bad-ledger.json", "{}");
    refused_with(
        &run(&[pin[0], pin[1], "--seen", &bad]),
        "invalid_seen_ledger",
    );
    let live = SeenEntry {
        referrer_key_id: "a".repeat(64),
        referral_id: String::new(),
        signed_sha256: "b".repeat(64),
        expires_at: EXPIRES_AT.to_owned(),
    };
    let many: Vec<SeenEntry> = (0..MAX_SEEN_ENTRIES)
        .map(|index| SeenEntry {
            referral_id: format!("11111111-1111-4111-8111-{index:012x}"),
            ..live.clone()
        })
        .collect();
    let full = ws.write("full.json", &ledger(&many));
    let next = ws.text("next.json");
    refused_with(
        &run(&[pin[0], pin[1], "--seen", &full, "--seen-out", &next]),
        "seen_ledger_full",
    );
    assert!(!exists(&next));

    let usage = |args: &[&str]| {
        let output = cli(args);
        assert!(!output.status.success());
        assert!(String::from_utf8_lossy(&output.stderr).starts_with("usage:"));
    };
    usage(&["verify-referral"]);
    usage(&["verify-referral", pin[0], pin[1]]);
    usage(&["verify-referral", &file, &file, pin[0], pin[1]]);
    usage(&["verify-referral", &file, "--unknown"]);
    usage(&["verify-referral", &file, "--now"]);
    usage(&["verify-referral", &file, "--now", NOW, "--now", NOW]);
    usage(&["verify-referral", &file, "--trusted-key-id"]);
    usage(&["verify-referral", &file, "--audience"]);
    usage(&["verify-referral", &file, "--seen"]);
    usage(&["verify-referral", &file, "--seen-out"]);
    usage(&[
        "verify-referral",
        &file,
        "--require-audience",
        "--require-audience",
    ]);
}

#[test]
fn the_sign_command_refuses_and_writes_nothing() {
    let ws = Workspace::new();
    let referrer = ed25519("cli referrer");
    let key = ws.key("referrer.key", &referrer);
    let good = ws.write("draft.json", &draft().to_string());
    let out = ws.text("out.json");
    let sign = |draft: &str, extra: &[&str]| {
        cli(&[
            &["sign-referral", draft, key.as_str(), "--out", out.as_str()][..],
            extra,
        ]
        .concat())
    };

    fails_with(&sign(&good, &["--now", "2026-12-09T00:00:00Z"]), "expired");
    fails_with(&sign(&good, &["--now", "soon"]), "invalid_evaluation_time");
    let signed = ws.write("signed.json", &issue(&draft(), &referrer));
    fails_with(&sign(&signed, &["--now", NOW]), "invalid_referral_draft");
    let large = ws.write("large.json", &" ".repeat(MAX_REFERRAL_BYTES + 1));
    fails_with(&sign(&large, &["--now", NOW]), "referral_too_large");
    fails_with(
        &sign(&ws.text("absent.json"), &["--now", NOW]),
        "input_unreadable",
    );
    fails_with(
        &cli(&[
            "sign-referral",
            &good,
            &ws.text("absent.key"),
            "--out",
            &out,
        ]),
        "key_file_unreadable",
    );
    let not_a_key = ws.text("not-a-key.key");
    write_new(Path::new(&not_a_key), b"{}", true).unwrap();
    fails_with(
        &cli(&["sign-referral", &good, &not_a_key, "--out", &out]),
        "invalid_key_file",
    );
    // The system clock path: a 2026 draft is expired or not yet valid outside its window.
    let clock = sign(&good, &[]);
    let now = now_unix();
    if now >= seconds(EXPIRES_AT) {
        fails_with(&clock, "expired");
    } else if now < seconds(ISSUED_AT) - 300 {
        fails_with(&clock, "not_yet_valid");
    } else {
        assert!(clock.status.success());
        fs::remove_file(&out).unwrap();
    }
    assert!(!exists(&out));

    let usage = |args: &[&str]| {
        let output = cli(args);
        assert!(!output.status.success());
        assert!(String::from_utf8_lossy(&output.stderr).starts_with("usage:"));
    };
    usage(&["sign-referral", &good, &key]);
    usage(&["sign-referral", &good, "--out", &out]);
    usage(&["sign-referral", &good, &key, "--out"]);
    usage(&["sign-referral", &good, &key, "--out", &out, "--now"]);
    usage(&["sign-referral", &good, &key, "--out", &out, "--out", &out]);
    usage(&[
        "sign-referral",
        &good,
        &key,
        "--out",
        &out,
        "--previous",
        &good,
    ]);
    assert!(!exists(&out));
}
