//! Seal and renewal issuing: deterministic issuing vectors, byte-for-byte reproduction of the
//! existing seal and renewal vectors, round trips through the verifiers, and failure paths.
//!
//! Regenerate `conformance/vectors/archive-seal-issuing-vectors.json` with
//! `AGENTCIV_WRITE_SEAL_ISSUING_VECTORS=1 cargo test -p agentciv-archive --features pq-seal
//! --test issue`.

use agentciv_archive::issue::files::{read_key_file, write_new};
use agentciv_archive::issue::{
    IssueError, IssueOptions, KEY_FILE_VERSION, MAX_KEY_FILE_BYTES, MAX_TIME_ANCHOR_FILE_BYTES,
    MlDsaRandomness, RECOMMENDED_ALGORITHM, SealKey, canonical_utc, issuing_supported,
    parse_algorithm, private_key_len,
};
use agentciv_archive::{
    DefaultSealVerifier, PQ_SEAL_ENABLED, SealAlgorithm, SealError, SealPolicy, encode_base64,
    issue_renewal, issue_seal, seal_file_sha256, verify_seal_chain, verify_seal_envelope,
};
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use std::fs;

const VECTORS_PATH: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../conformance/vectors/archive-seal-issuing-vectors.json"
);
const VECTORS: &str =
    include_str!("../../../conformance/vectors/archive-seal-issuing-vectors.json");
const CRYPTO_VECTORS: &str =
    include_str!("../../../conformance/vectors/archive-seal-crypto-vectors.json");
const RENEWAL_VECTORS: &str =
    include_str!("../../../conformance/vectors/archive-seal-renewal-vectors.json");
const FIXTURE_BUNDLE: &str =
    include_str!("../../../conformance/fixtures/valid/archive-bundle.json");
const KEY_FIXTURE: &str = include_str!("../../../conformance/fixtures/valid/archive-seal-key.json");
const KEY_SCHEMA: &str = include_str!("../../../schemas/archive-seal-key.schema.json");
const FORMAT: &str = "agentciv-archive-seal-issuing-vectors/0.1";
const CREATED_AT: &str = "2026-12-01T00:00:00Z";
const SEALED_AT: &str = "2026-12-01T00:00:00Z";
const RENEWED_AT: &str = "2026-12-02T00:00:00Z";
const RENEWED_AGAIN_AT: &str = "2026-12-03T00:00:00Z";
const TEST_KEY_NOTE: &str =
    "Public test key from archive-seal-crypto-vectors; never use it to seal real records.";
const PQ: &str = "pq-seal";

fn bundle() -> String {
    FIXTURE_BUNDLE.replace("\r\n", "\n")
}

fn unhex(text: &str) -> Vec<u8> {
    (0..text.len())
        .step_by(2)
        .map(|index| u8::from_str_radix(&text[index..index + 2], 16).unwrap())
        .collect()
}

fn requires(alg: SealAlgorithm) -> Option<&'static str> {
    (alg != SealAlgorithm::Ed25519).then_some(PQ)
}

fn available(value: &Value) -> bool {
    PQ_SEAL_ENABLED || value["requires_feature"].is_null()
}

fn options(sealed_at: &str) -> IssueOptions<'_> {
    IssueOptions {
        sealed_at,
        signer_note: Some(TEST_KEY_NOTE),
        time_anchor_json: None,
        ml_dsa_randomness: MlDsaRandomness::ZeroForTestVectors,
    }
}

/// Private key bytes of a key recorded in `archive-seal-crypto-vectors.json`.
fn crypto_key(name: &str) -> (SealAlgorithm, Vec<u8>) {
    let keys: Value = serde_json::from_str(CRYPTO_VECTORS).unwrap();
    let key = &keys["keys"][name];
    let alg = parse_algorithm(key["alg"].as_str().unwrap()).unwrap();
    let hex = [
        "fips205_private_key_hex",
        "rfc10073_private_key_hex",
        "ml_dsa_65_seed_hex",
        "ed25519_secret_hex",
    ]
    .iter()
    .find_map(|field| key[*field].as_str())
    .unwrap();
    (alg, unhex(hex))
}

fn key_from(name: &str) -> SealKey {
    let (alg, private) = crypto_key(name);
    SealKey::from_private_key(alg, &private, CREATED_AT).unwrap()
}

fn key_file_value(key: &SealKey) -> Value {
    serde_json::from_str(&key.to_key_file()).unwrap()
}

fn key_schema() -> jsonschema::Validator {
    jsonschema::options()
        .should_validate_formats(true)
        .build(&serde_json::from_str(KEY_SCHEMA).unwrap())
        .unwrap()
}

// ---------------------------------------------------------------------------
// Issuing vectors
// ---------------------------------------------------------------------------

struct Generated {
    key_files: Vec<Value>,
    seals: Vec<Value>,
    renewals: Vec<Value>,
    invalid_key_files: Vec<Value>,
}

const KEY_NAMES: [&str; 5] = [
    "ed25519_a",
    "ed25519_b",
    "ml_dsa_65_a",
    "composite_a",
    "slh_dsa_sha2_128s_a",
];

fn mutated(base: &Value, edit: impl FnOnce(&mut Map<String, Value>)) -> String {
    let mut object = base.as_object().unwrap().clone();
    edit(&mut object);
    let mut text = serde_json::to_string_pretty(&Value::Object(object)).unwrap();
    text.push('\n');
    text
}

fn invalid(id: &str, mutation: &str, error: IssueError, schema_valid: bool, text: String) -> Value {
    json!({"id": id, "mutation": mutation, "requires_feature": null,
        "expected_error": error.code(), "schema_valid": schema_valid, "key_file_utf8": text})
}

fn invalid_pq(
    id: &str,
    mutation: &str,
    error: IssueError,
    schema_valid: bool,
    text: String,
) -> Value {
    let mut value = invalid(id, mutation, error, schema_valid, text);
    value["requires_feature"] = json!(PQ);
    value
}

fn invalid_key_files() -> Vec<Value> {
    let base = key_file_value(&key_from("ed25519_a"));
    let other = key_file_value(&key_from("ed25519_b"));
    let text = key_from("ed25519_a").to_key_file().to_string();
    let mut private = base["private_key_b64"].as_str().unwrap().to_owned();
    private.replace_range(42..43, "B");
    let mut invalid = vec![
        invalid(
            "unknown-field",
            "adds a passphrase_hint member",
            IssueError::InvalidKeyFile,
            false,
            mutated(&base, |object| {
                object.insert("passphrase_hint".into(), json!("none"));
            }),
        ),
        invalid(
            "wrong-version",
            "key_file_version is agentciv-archive-seal-key/0.0",
            IssueError::InvalidKeyFile,
            false,
            mutated(&base, |object| {
                object.insert(
                    "key_file_version".into(),
                    json!("agentciv-archive-seal-key/0.0"),
                );
            }),
        ),
        invalid(
            "missing-private-key",
            "private_key_b64 removed",
            IssueError::InvalidKeyFile,
            false,
            mutated(&base, |object| {
                object.remove("private_key_b64");
            }),
        ),
        invalid(
            "duplicate-member",
            "a second alg member naming ml-dsa-65 (parsers that keep the last member see an ml-dsa-65 key with Ed25519 lengths)",
            IssueError::InvalidKeyFile,
            false,
            text.replacen(
                "\"alg\": \"ed25519\",",
                "\"alg\": \"ed25519\",\n  \"alg\": \"ml-dsa-65\",",
                1,
            ),
        ),
        invalid(
            "uppercase-key-id",
            "key_id in uppercase hex",
            IssueError::InvalidKeyFile,
            false,
            mutated(&base, |object| {
                let upper = object["key_id"].as_str().unwrap().to_uppercase();
                object.insert("key_id".into(), json!(upper));
            }),
        ),
        invalid(
            "non-canonical-created-at",
            "created_at with fractional seconds",
            IssueError::InvalidCreatedAt,
            false,
            mutated(&base, |object| {
                object.insert("created_at".into(), json!("2026-12-01T00:00:00.5Z"));
            }),
        ),
        invalid(
            "non-canonical-private-key-base64",
            "last private_key_b64 character changed so the trailing bits are not zero",
            IssueError::InvalidBase64,
            true,
            mutated(&base, |object| {
                object.insert("private_key_b64".into(), json!(private));
            }),
        ),
        invalid(
            "truncated-private-key",
            "private key of 31 bytes (also 44 base64 characters, so only the decoded length check catches it)",
            IssueError::InvalidPrivateKeyLength,
            true,
            mutated(&base, |object| {
                let (_, bytes) = crypto_key("ed25519_a");
                object.insert("private_key_b64".into(), json!(encode_base64(&bytes[..31])));
            }),
        ),
        invalid(
            "public-key-of-another-key",
            "pubkey_b64 and key_id of ed25519_b with the private key of ed25519_a",
            IssueError::KeyMaterialMismatch,
            true,
            mutated(&base, |object| {
                object.insert("pubkey_b64".into(), other["pubkey_b64"].clone());
                object.insert("key_id".into(), other["key_id"].clone());
            }),
        ),
        invalid(
            "key-id-of-another-key",
            "key_id of ed25519_b; pubkey_b64 and private key of ed25519_a",
            IssueError::KeyMaterialMismatch,
            true,
            mutated(&base, |object| {
                object.insert("key_id".into(), other["key_id"].clone());
            }),
        ),
    ];
    if PQ_SEAL_ENABLED {
        invalid.extend(invalid_slh_key_files());
    }
    invalid
}

/// SLH-DSA key file failures. Building them needs the `pq-seal` key derivation.
fn invalid_slh_key_files() -> Vec<Value> {
    let base = key_file_value(&key_from("ed25519_a"));
    let slh = key_file_value(&key_from("slh_dsa_sha2_128s_a"));
    let (_, private) = crypto_key("slh_dsa_sha2_128s_a");
    let mut corrupted = private.clone();
    corrupted[63] ^= 0x01;
    vec![
        invalid_pq(
            "slh-dsa-alg-with-ed25519-key-material",
            "alg slh-dsa-sha2-128s with the 32-byte Ed25519 key material of ed25519_a",
            IssueError::InvalidPrivateKeyLength,
            false,
            mutated(&base, |object| {
                object.insert("alg".into(), json!("slh-dsa-sha2-128s"));
            }),
        ),
        invalid_pq(
            "slh-dsa-corrupted-pk-root",
            "the last byte of the private key (inside PK.root) flipped; SK.seed, SK.prf, and PK.seed no longer derive it",
            IssueError::KeyMaterialMismatch,
            true,
            mutated(&slh, |object| {
                object.insert("private_key_b64".into(), json!(encode_base64(&corrupted)));
            }),
        ),
    ]
}

fn issued_value(
    id: &str,
    key: &str,
    prior: Option<&str>,
    issued: &agentciv_archive::IssuedFile,
) -> Value {
    let alg = issued.report.alg;
    json!({
        "id": id,
        "key": key,
        "prior": prior,
        "requires_feature": requires(alg),
        "sealed_at": issued.report.sealed_at,
        "signer_note": TEST_KEY_NOTE,
        "preimage_sha256": issued.report.preimage_sha256,
        "file_sha256": issued.report.file_sha256,
        "file_utf8": issued.file,
    })
}

fn generate() -> Generated {
    let bundle = bundle();
    let mut key_files = Vec::new();
    for name in KEY_NAMES {
        let (alg, _) = crypto_key(name);
        if !issuing_supported(alg) {
            continue;
        }
        let key = key_from(name);
        key_files.push(json!({
            "id": name,
            "alg": alg.as_str(),
            "requires_feature": requires(alg),
            "private_key_source": format!("archive-seal-crypto-vectors.json keys.{name}"),
            "key_file_utf8": key.to_key_file().as_str(),
            "public_summary": serde_json::to_value(key.public_summary()).unwrap(),
        }));
    }
    let mut seals = Vec::new();
    let mut seal_files = Map::new();
    for (id, name) in [
        ("ed25519-seal", "ed25519_a"),
        ("ml-dsa-65-seal", "ml_dsa_65_a"),
        ("ed25519+ml-dsa-65-seal", "composite_a"),
        ("slh-dsa-sha2-128s-seal", "slh_dsa_sha2_128s_a"),
    ] {
        if !issuing_supported(crypto_key(name).0) {
            continue;
        }
        let issued = issue_seal(&bundle, &key_from(name), &options(SEALED_AT)).unwrap();
        seal_files.insert(id.into(), json!(issued.file));
        seals.push(issued_value(id, name, None, &issued));
    }
    let mut renewals = Vec::new();
    for (id, name, prior, at) in [
        (
            "ed25519-b-renews-ed25519-seal",
            "ed25519_b",
            "ed25519-seal",
            RENEWED_AT,
        ),
        (
            "ed25519+ml-dsa-65-renews-ed25519-seal",
            "composite_a",
            "ed25519-seal",
            RENEWED_AT,
        ),
        (
            "ed25519-b-renews-the-hybrid-renewal",
            "ed25519_b",
            "ed25519+ml-dsa-65-renews-ed25519-seal",
            RENEWED_AGAIN_AT,
        ),
        (
            "slh-dsa-sha2-128s-renews-ed25519-seal",
            "slh_dsa_sha2_128s_a",
            "ed25519-seal",
            RENEWED_AT,
        ),
    ] {
        let Some(prior_file) = seal_files.get(prior).and_then(Value::as_str) else {
            continue;
        };
        if !issuing_supported(crypto_key(name).0) {
            continue;
        }
        let issued = issue_renewal(&bundle, prior_file, &key_from(name), &options(at)).unwrap();
        let mut value = issued_value(id, name, Some(prior), &issued);
        if prior != "ed25519-seal" {
            value["requires_feature"] = json!(PQ);
        }
        seal_files.insert(id.into(), json!(issued.file));
        renewals.push(value);
    }
    Generated {
        key_files,
        seals,
        renewals,
        invalid_key_files: invalid_key_files(),
    }
}

fn recorded() -> Value {
    serde_json::from_str(VECTORS).unwrap()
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

#[test]
fn recorded_issuing_vectors_regenerate_byte_for_byte_from_fixed_seeds() {
    let generated = generate();
    let mut file = recorded();
    if std::env::var_os("AGENTCIV_WRITE_SEAL_ISSUING_VECTORS").is_some() {
        if !PQ_SEAL_ENABLED {
            panic!("write vectors with --features pq-seal");
        }
        file["key_files"] = Value::Array(generated.key_files.clone());
        file["seals"] = Value::Array(generated.seals.clone());
        file["renewals"] = Value::Array(generated.renewals.clone());
        file["invalid_key_files"] = Value::Array(generated.invalid_key_files.clone());
        let mut text = serde_json::to_string_pretty(&file).unwrap();
        text.push('\n');
        fs::write(VECTORS_PATH, text).unwrap();
    }
    assert_eq!(file["format"], FORMAT);
    assert_eq!(filtered(&file["key_files"]), generated.key_files);
    assert_eq!(filtered(&file["seals"]), generated.seals);
    assert_eq!(filtered(&file["renewals"]), generated.renewals);
    assert_eq!(
        filtered(&file["invalid_key_files"]),
        generated.invalid_key_files
    );
    if PQ_SEAL_ENABLED {
        assert_eq!(file["key_files"].as_array().unwrap().len(), 5);
        assert_eq!(file["seals"].as_array().unwrap().len(), 4);
        assert_eq!(file["renewals"].as_array().unwrap().len(), 4);
        assert_eq!(file["invalid_key_files"].as_array().unwrap().len(), 12);
    }
}

#[test]
fn recorded_key_files_parse_match_the_schema_and_the_fixture() {
    let schema = key_schema();
    let file = recorded();
    for vector in file["key_files"].as_array().unwrap() {
        let text = vector["key_file_utf8"].as_str().unwrap();
        assert!(
            schema.is_valid(&serde_json::from_str(text).unwrap()),
            "{}",
            vector["id"]
        );
        let parsed = SealKey::parse_key_file(text);
        if available(vector) {
            let key = parsed.unwrap();
            assert_eq!(
                serde_json::to_value(key.public_summary()).unwrap(),
                vector["public_summary"]
            );
            assert_eq!(key.to_key_file().as_str(), text);
        } else {
            assert_eq!(parsed.unwrap_err(), IssueError::UnsupportedAlgorithm);
        }
    }
    assert_eq!(
        KEY_FIXTURE.replace("\r\n", "\n"),
        file["key_files"][0]["key_file_utf8"].as_str().unwrap()
    );
    for vector in filtered(&file["invalid_key_files"]) {
        let text = vector["key_file_utf8"].as_str().unwrap();
        assert_eq!(
            SealKey::parse_key_file(text).unwrap_err().code(),
            vector["expected_error"].as_str().unwrap(),
            "{}",
            vector["id"]
        );
        let value: Value = serde_json::from_str(text).unwrap();
        assert_eq!(
            schema.is_valid(&value),
            vector["schema_valid"].as_bool().unwrap(),
            "{}",
            vector["id"]
        );
    }
}

#[test]
fn recorded_issued_seals_and_renewals_verify_as_chains() {
    let bundle = bundle();
    let file = recorded();
    let mut files = Map::new();
    for seal in filtered(&file["seals"]) {
        let text = seal["file_utf8"].as_str().unwrap();
        let report = verify_seal_envelope(&bundle, text, &DefaultSealVerifier).unwrap();
        assert!(report.cryptographic_signature_verified);
        assert_eq!(
            seal_file_sha256(text),
            seal["file_sha256"].as_str().unwrap()
        );
        files.insert(
            seal["id"].as_str().unwrap().into(),
            seal["file_utf8"].clone(),
        );
    }
    let renewals = filtered(&file["renewals"]);
    for renewal in &renewals {
        files.insert(
            renewal["id"].as_str().unwrap().into(),
            renewal["file_utf8"].clone(),
        );
        let mut chain = vec![renewal["file_utf8"].as_str().unwrap()];
        let mut prior = renewal["prior"].as_str();
        while let Some(id) = prior {
            chain.insert(0, files[id].as_str().unwrap());
            prior = renewals
                .iter()
                .find(|value| value["id"] == id)
                .and_then(|value| value["prior"].as_str());
        }
        let report = verify_seal_chain(
            &bundle,
            chain[0],
            &chain[1..],
            &SealPolicy::default(),
            1_800_000_000,
            &DefaultSealVerifier,
        )
        .unwrap();
        assert!(report.chain_verified && report.policy_satisfied);
        assert_eq!(report.chain_length, chain.len());
    }
}

// ---------------------------------------------------------------------------
// Reproduction of the earlier vector files
// ---------------------------------------------------------------------------

#[test]
fn issued_seals_equal_the_recorded_crypto_vector_seals() {
    let bundle = bundle();
    let vectors: Value = serde_json::from_str(CRYPTO_VECTORS).unwrap();
    let mut count = 0;
    for vector in vectors["positive"].as_array().unwrap() {
        if !available(vector) {
            continue;
        }
        let key = key_from(vector["key"].as_str().unwrap());
        let seal = &vector["seal"];
        let issued = issue_seal(
            &bundle,
            &key,
            &IssueOptions {
                sealed_at: seal["sealed_at"].as_str().unwrap(),
                signer_note: seal["signer_note"].as_str(),
                time_anchor_json: None,
                ml_dsa_randomness: MlDsaRandomness::ZeroForTestVectors,
            },
        )
        .unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(&issued.file).unwrap(),
            *seal,
            "{}",
            vector["id"]
        );
        assert_eq!(issued.report.preimage_sha256, vector["preimage_sha256"]);
        count += 1;
    }
    assert_eq!(count, if PQ_SEAL_ENABLED { 4 } else { 1 });
}

/// Every signing key in `archive-seal-renewal-vectors.json`, rebuilt from its derivation labels.
fn renewal_vector_keys() -> Vec<SealKey> {
    let vectors: Value = serde_json::from_str(RENEWAL_VECTORS).unwrap();
    vectors["keys"]
        .as_object()
        .unwrap()
        .values()
        .filter_map(|key| {
            let alg = parse_algorithm(key.get("alg")?.as_str()?).ok()?;
            if !issuing_supported(alg) {
                return None;
            }
            let private: Vec<u8> = key["derivation"]
                .as_str()
                .unwrap()
                .split('"')
                .skip(1)
                .step_by(2)
                .flat_map(|label| Sha256::digest(label.as_bytes()).to_vec())
                .collect();
            let derived = SealKey::from_private_key(alg, &private, CREATED_AT).unwrap();
            assert_eq!(
                derived.public_summary().pubkey_b64,
                key["pubkey_b64"].as_str()?
            );
            Some(derived)
        })
        .collect()
}

#[test]
fn issued_links_reproduce_every_valid_renewal_vector_file_byte_for_byte() {
    let bundle = bundle();
    let vectors: Value = serde_json::from_str(RENEWAL_VECTORS).unwrap();
    let keys = renewal_vector_keys();
    let mut reproduced = 0;
    for case in vectors["chain_cases"].as_array().unwrap() {
        if !available(case) || !case["expected"]["error"].is_null() {
            continue;
        }
        let files: Vec<&str> = case["files"]
            .as_array()
            .unwrap()
            .iter()
            .map(|file| file.as_str().unwrap())
            .collect();
        for (index, file) in files.iter().enumerate() {
            let value: Value = serde_json::from_str(file).unwrap();
            let key = keys
                .iter()
                .find(|key| value["pubkey_b64"] == key.public_summary().pubkey_b64.as_str())
                .unwrap();
            let anchor = value
                .get("time_anchor")
                .map(|anchor| serde_json::to_string(anchor).unwrap());
            let options = IssueOptions {
                sealed_at: value["sealed_at"].as_str().unwrap(),
                signer_note: value["signer_note"].as_str(),
                time_anchor_json: anchor.as_deref(),
                ml_dsa_randomness: MlDsaRandomness::ZeroForTestVectors,
            };
            let issued = if index == 0 {
                issue_seal(&bundle, key, &options)
            } else {
                issue_renewal(&bundle, files[index - 1], key, &options)
            }
            .unwrap();
            assert_eq!(issued.file, *file, "{} link {index}", case["id"]);
            assert_eq!(issued.report.time_anchor_present, anchor.is_some());
            reproduced += 1;
        }
    }
    assert_eq!(reproduced, if PQ_SEAL_ENABLED { 26 } else { 17 });
}

// ---------------------------------------------------------------------------
// Round trips and failure paths
// ---------------------------------------------------------------------------

#[test]
fn generated_keys_round_trip_seal_and_renew_for_every_issuable_algorithm() {
    let bundle = bundle();
    for alg in SealAlgorithm::ALL {
        let generated = SealKey::generate(alg, CREATED_AT);
        if !issuing_supported(alg) {
            assert_eq!(generated.unwrap_err(), IssueError::UnsupportedAlgorithm);
            continue;
        }
        let key = generated.unwrap();
        let again = SealKey::generate(alg, CREATED_AT).unwrap();
        assert_ne!(key.key_id(), again.key_id(), "fresh randomness per key");
        assert_eq!(key.alg(), alg);
        assert_eq!(key.created_at(), CREATED_AT);
        assert_eq!(key.pubkey().len(), alg.pubkey_len());
        let reparsed = SealKey::parse_key_file(&key.to_key_file()).unwrap();
        assert_eq!(reparsed.key_id(), key.key_id());
        let debug = format!("{key:?}");
        let private = key_file_value(&key)["private_key_b64"]
            .as_str()
            .unwrap()
            .to_owned();
        assert!(!debug.contains(&private) && debug.contains(key.key_id()));

        let seal = issue_seal(&bundle, &key, &options(SEALED_AT)).unwrap();
        assert_eq!(seal.report.kind, "seal");
        assert_eq!(seal.report.sealed_at_basis, "signer_claimed");
        assert_eq!(seal.report.source_authenticity, "key_possession_only");
        assert!(!seal.report.authority_transferred && seal.report.self_verified);
        assert_eq!(seal.report.time_anchor_verification, "not_present");
        let report = verify_seal_envelope(&bundle, &seal.file, &DefaultSealVerifier).unwrap();
        assert_eq!(report.alg, alg);
        let renewal = issue_renewal(&bundle, &seal.file, &again, &options(RENEWED_AT)).unwrap();
        assert_eq!(
            renewal.report.prior_seal_sha256.as_deref(),
            Some(seal.report.file_sha256.as_str())
        );
        let chain = verify_seal_chain(
            &bundle,
            &seal.file,
            &[&renewal.file],
            &SealPolicy::default(),
            1_800_000_000,
            &DefaultSealVerifier,
        )
        .unwrap();
        assert!(chain.policy_satisfied);
    }
    assert_eq!(
        SealKey::generate(RECOMMENDED_ALGORITHM, CREATED_AT).is_ok(),
        PQ_SEAL_ENABLED
    );
}

#[test]
fn key_construction_rejects_bad_inputs_and_failing_randomness() {
    let (_, secret) = crypto_key("ed25519_a");
    let ed = SealAlgorithm::Ed25519;
    assert_eq!(
        SealKey::from_private_key(ed, &secret[..31], CREATED_AT).unwrap_err(),
        IssueError::InvalidPrivateKeyLength
    );
    assert_eq!(
        SealKey::from_private_key(ed, &secret, "2026-12-01").unwrap_err(),
        IssueError::InvalidCreatedAt
    );
    let slh = SealAlgorithm::SlhDsaSha2_128s;
    assert_eq!(
        SealKey::from_private_key(slh, &secret, CREATED_AT).unwrap_err(),
        if PQ_SEAL_ENABLED {
            IssueError::InvalidPrivateKeyLength
        } else {
            IssueError::UnsupportedAlgorithm
        }
    );
    // 64 bytes whose last 16 are not the PK.root the first 48 derive.
    assert_eq!(
        SealKey::from_private_key(slh, &[7; 64], CREATED_AT).unwrap_err(),
        if PQ_SEAL_ENABLED {
            IssueError::KeyMaterialMismatch
        } else {
            IssueError::UnsupportedAlgorithm
        }
    );
    assert_eq!(
        SealKey::generate_with(ed, CREATED_AT, |_| Err(IssueError::RandomnessUnavailable))
            .unwrap_err()
            .code(),
        "randomness_unavailable"
    );
    // SLH-DSA key generation draws 48 bytes (SK.seed, SK.prf, PK.seed) and computes PK.root.
    let drawn = std::cell::Cell::new(0);
    let generated = SealKey::generate_with(slh, CREATED_AT, |buffer| {
        drawn.set(buffer.len());
        buffer.fill(9);
        Ok(())
    });
    if PQ_SEAL_ENABLED {
        let key = generated.unwrap();
        assert_eq!(drawn.get(), 48);
        assert_eq!(key.pubkey().len(), 32);
        assert_eq!(&key.pubkey()[..16], &[9; 16]);
        let reparsed = SealKey::parse_key_file(&key.to_key_file()).unwrap();
        assert_eq!(reparsed.key_id(), key.key_id());
    } else {
        assert_eq!(generated.unwrap_err(), IssueError::UnsupportedAlgorithm);
        assert_eq!(drawn.get(), 0);
    }
    for alg in [SealAlgorithm::MlDsa65, SealAlgorithm::Ed25519MlDsa65] {
        let key =
            SealKey::from_private_key(alg, &vec![7; private_key_len(alg).unwrap()], CREATED_AT);
        assert_eq!(key.is_ok(), PQ_SEAL_ENABLED);
    }
    assert_eq!(private_key_len(slh), Some(64));
    assert_eq!(
        parse_algorithm("rsa").unwrap_err().code(),
        "unknown_algorithm"
    );
    assert_eq!(canonical_utc("2026-12-01T00:00:60Z"), None);
    assert!(canonical_utc(SEALED_AT).is_some());
    let huge = format!("{{\"pad\":\"{}\"}}", "x".repeat(MAX_KEY_FILE_BYTES));
    assert_eq!(
        SealKey::parse_key_file(&huge).unwrap_err(),
        IssueError::KeyFileTooLarge
    );
    assert_eq!(KEY_FILE_VERSION, "agentciv-archive-seal-key/0.1-draft");
}

#[cfg(not(feature = "pq-seal"))]
#[test]
fn a_build_without_pq_seal_refuses_post_quantum_key_files() {
    let file = recorded();
    for vector in file["key_files"].as_array().unwrap() {
        if vector["requires_feature"].is_null() {
            continue;
        }
        assert_eq!(
            SealKey::parse_key_file(vector["key_file_utf8"].as_str().unwrap()).unwrap_err(),
            IssueError::UnsupportedAlgorithm
        );
    }
}

#[test]
fn issuing_options_are_checked_before_signing() {
    let bundle = bundle();
    let key = key_from("ed25519_a");
    let issue = |options: IssueOptions<'_>| issue_seal(&bundle, &key, &options).unwrap_err();
    assert_eq!(
        issue(IssueOptions {
            sealed_at: "2026-12-01 00:00:00",
            ..IssueOptions::default()
        }),
        IssueError::InvalidSealedAt
    );
    let note = "n".repeat(257);
    assert_eq!(
        issue(IssueOptions {
            sealed_at: SEALED_AT,
            signer_note: Some(&note),
            time_anchor_json: None,
            ..IssueOptions::default()
        })
        .code(),
        "signer_note_too_large"
    );
    let anchor = |text: &str| {
        issue(IssueOptions {
            sealed_at: SEALED_AT,
            signer_note: None,
            time_anchor_json: Some(text),
            ..IssueOptions::default()
        })
    };
    assert_eq!(anchor("not json"), IssueError::InvalidTimeAnchor);
    assert_eq!(
        anchor("{\"kind\":\"roughtime\"}"),
        IssueError::InvalidTimeAnchor
    );
    assert_eq!(
        anchor(&"x".repeat(MAX_TIME_ANCHOR_FILE_BYTES + 1)),
        IssueError::TimeAnchorFileTooLarge
    );
    let wrong_digest = json!({"kind": "roughtime", "anchored_digest_sha256": "0".repeat(64),
        "observed_at": SEALED_AT, "authority": "roughtime.example", "proof_base64": "AAAA"});
    assert_eq!(
        anchor(&wrong_digest.to_string()).code(),
        "time_anchor_digest_mismatch"
    );
    let mut bad_time = wrong_digest.clone();
    bad_time["observed_at"] = json!("yesterday");
    assert_eq!(anchor(&bad_time.to_string()), IssueError::InvalidTimeAnchor);
    assert_eq!(
        issue_seal("{}", &key, &options(SEALED_AT)).unwrap_err(),
        IssueError::Seal(SealError::InvalidBundle("invalid_bundle"))
    );
}

#[test]
fn renewal_requires_a_verifiable_prior_link_over_the_same_bundle() {
    let bundle = bundle();
    let key = key_from("ed25519_a");
    let seal = issue_seal(&bundle, &key, &options(SEALED_AT)).unwrap();
    let renew = |prior: &str| issue_renewal(&bundle, prior, &key, &options(RENEWED_AT));
    let prior_code = |prior: &str| match renew(prior).unwrap_err() {
        IssueError::Prior(error) => error.code(),
        other => panic!("expected a prior-link error, got {other:?}"),
    };
    assert_eq!(prior_code("not json"), "invalid_json");
    assert_eq!(prior_code(&" ".repeat(64 * 1024 + 1)), "seal_too_large");
    assert_eq!(
        prior_code("{\"renewal_version\": 1}"),
        "invalid_renewal_schema"
    );
    let flipped = {
        let mut value: Value = serde_json::from_str(&seal.file).unwrap();
        let mut signature = value["signature_b64"].as_str().unwrap().to_owned();
        let first = if signature.starts_with('A') { "B" } else { "A" };
        signature.replace_range(0..1, first);
        value["signature_b64"] = json!(signature);
        serde_json::to_string_pretty(&value).unwrap()
    };
    assert_eq!(prior_code(&flipped), "cryptographic_verification_failed");
    let mut other_bundle: Value = serde_json::from_str(&bundle).unwrap();
    other_bundle["audience"] = json!(["someone-else"]);
    let other_bundle = serde_json::to_string(&other_bundle).unwrap();
    let foreign = issue_seal(&other_bundle, &key, &options(SEALED_AT)).unwrap();
    assert_eq!(prior_code(&foreign.file), "bundle_digest_mismatch");
    let error = renew(&foreign.file).unwrap_err();
    assert_eq!(error.to_string(), "prior link: bundle_digest_mismatch");
    assert_eq!(
        IssueError::SelfVerificationFailed.to_string(),
        "self_verification_failed"
    );
    // A renewal can itself be the prior link of the next renewal.
    let first = renew(&seal.file).unwrap();
    let second = issue_renewal(&bundle, &first.file, &key, &options(RENEWED_AGAIN_AT)).unwrap();
    assert_eq!(
        second.report.prior_seal_sha256.as_deref(),
        Some(first.report.file_sha256.as_str())
    );
    let tampered_renewal = first.file.replace(RENEWED_AT, RENEWED_AGAIN_AT);
    assert_eq!(
        prior_code(&tampered_renewal),
        "cryptographic_verification_failed"
    );
}

// ---------------------------------------------------------------------------
// Files
// ---------------------------------------------------------------------------

#[test]
fn new_files_are_never_overwritten_and_partial_files_are_not_left() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("seal.json");
    write_new(&path, b"first", false).unwrap();
    assert_eq!(write_new(&path, b"second", false), Err("output_exists"));
    assert_eq!(fs::read(&path).unwrap(), b"first");
    let missing = dir.path().join("missing-directory").join("seal.json");
    assert_eq!(write_new(&missing, b"x", false), Err("output_unwritable"));
    let names: Vec<_> = fs::read_dir(dir.path())
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert_eq!(names, vec![std::ffi::OsString::from("seal.json")]);
}

#[cfg(unix)]
#[test]
fn key_files_are_owner_only_and_permissive_files_are_refused() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("key.json");
    let key = key_from("ed25519_a");
    write_new(&path, key.to_key_file().as_bytes(), true).unwrap();
    let mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o600);
    assert_eq!(
        read_key_file(&path).unwrap().as_str(),
        key.to_key_file().as_str()
    );
    for mode in [0o640, 0o604, 0o660] {
        fs::set_permissions(&path, fs::Permissions::from_mode(mode)).unwrap();
        assert_eq!(read_key_file(&path), Err("key_file_permissions_too_open"));
    }
    fs::set_permissions(&path, fs::Permissions::from_mode(0o400)).unwrap();
    assert!(read_key_file(&path).is_ok());
}

#[test]
fn key_file_reads_are_bounded_and_strict() {
    let dir = tempfile::tempdir().unwrap();
    assert_eq!(
        read_key_file(&dir.path().join("absent.json")),
        Err("key_file_unreadable")
    );
    assert_eq!(read_key_file(dir.path()), Err("key_file_unreadable"));
    let large = dir.path().join("large.json");
    write_new(&large, &vec![b' '; MAX_KEY_FILE_BYTES + 1], true).unwrap();
    assert_eq!(read_key_file(&large), Err("key_file_too_large"));
    let binary = dir.path().join("binary.json");
    write_new(&binary, &[0xff, 0xfe], true).unwrap();
    assert_eq!(read_key_file(&binary), Err("invalid_key_file"));
}

#[test]
fn hedged_signing_is_the_default_and_differs_per_signature_while_verifying() {
    assert_eq!(MlDsaRandomness::default(), MlDsaRandomness::Hedged);
    let bundle = bundle();
    for name in [
        "ed25519_a",
        "ml_dsa_65_a",
        "composite_a",
        "slh_dsa_sha2_128s_a",
    ] {
        let (alg, _) = crypto_key(name);
        if !issuing_supported(alg) {
            continue;
        }
        let key = key_from(name);
        let hedged = IssueOptions {
            sealed_at: SEALED_AT,
            ..IssueOptions::default()
        };
        let first = issue_seal(&bundle, &key, &hedged).unwrap();
        let second = issue_seal(&bundle, &key, &hedged).unwrap();
        // The preimage, and so any time anchor bound to it, is the same either way.
        assert_eq!(first.report.preimage_sha256, second.report.preimage_sha256);
        for issued in [&first, &second] {
            verify_seal_envelope(&bundle, &issued.file, &DefaultSealVerifier).unwrap();
        }
        // Ed25519 is deterministic; ML-DSA-65, the hybrid, and SLH-DSA are hedged.
        assert_eq!(
            first.file == second.file,
            alg == SealAlgorithm::Ed25519,
            "{name}"
        );
    }
}
