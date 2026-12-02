//! Real cryptographic seal vectors: deterministic generation from fixed seeds, recorded
//! conformance vectors, RFC 8032 and RFC 10073 known-answer tests, and negative cases. The NIST
//! ACVP SLH-DSA known-answer tests are in `slh_dsa_acvp.rs`.
//!
//! Regenerate `conformance/vectors/archive-seal-crypto-vectors.json` with
//! `AGENTCIV_WRITE_SEAL_CRYPTO_VECTORS=1 cargo test -p agentciv-archive --features pq-seal
//! --test seal_crypto`. The RFC known-answer sections are preserved verbatim when writing.

use agentciv_archive::seal_crypto::{
    COMPOSITE_LABEL_MLDSA65_ED25519_SHA512, COMPOSITE_PREFIX, composite_message_representative,
    verify_ed25519,
};
use agentciv_archive::{
    ArchiveSeal, DefaultSealVerifier, PQ_SEAL_ENABLED, PREIMAGE_VERSION, SEAL_VERSION,
    SealAlgorithm, SealError, SealVerifier, build_seal_preimage, compute_key_id,
    compute_root_digest, compute_seal_preimage_sha256, encode_base64, inspect_seal_envelope,
    inspect_seal_with_verifier, verify_seal_envelope,
};
use ed25519_dalek::Signer;
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use std::fs;
use std::process::{Command, Output};

const VECTORS_PATH: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../conformance/vectors/archive-seal-crypto-vectors.json"
);
const VECTORS: &str = include_str!("../../../conformance/vectors/archive-seal-crypto-vectors.json");
const FIXTURE_BUNDLE: &str =
    include_str!("../../../conformance/fixtures/valid/archive-bundle.json");
const FIXTURE_SEAL: &str = include_str!("../../../conformance/fixtures/valid/archive-seal.json");
const FORMAT: &str = "agentciv-archive-seal-crypto-vectors/0.1";
const SEALED_AT: &str = "2026-12-01T00:00:00Z";
const ALTERED_SEALED_AT: &str = "2026-12-02T00:00:00Z";
#[cfg(feature = "pq-seal")]
const PQ: &str = "pq-seal";

fn bundle() -> String {
    FIXTURE_BUNDLE.replace("\r\n", "\n")
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn unhex(text: &str) -> Vec<u8> {
    assert!(text.len().is_multiple_of(2), "odd hex length");
    (0..text.len())
        .step_by(2)
        .map(|index| u8::from_str_radix(&text[index..index + 2], 16).expect("hex digit"))
        .collect()
}

fn seed(label: &str) -> [u8; 32] {
    Sha256::digest(label.as_bytes()).into()
}

fn seed_label(name: &str) -> String {
    format!("{FORMAT} {name}")
}

fn cli(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_agentciv-archive"))
        .args(args)
        .output()
        .unwrap()
}

// ---------------------------------------------------------------------------
// Deterministic signing helpers (test-only; the library ships verification only).
// ---------------------------------------------------------------------------

fn ed25519_public(secret: &[u8; 32]) -> Vec<u8> {
    ed25519_dalek::SigningKey::from_bytes(secret)
        .verifying_key()
        .to_bytes()
        .to_vec()
}

fn ed25519_sign(secret: &[u8; 32], message: &[u8]) -> Vec<u8> {
    ed25519_dalek::SigningKey::from_bytes(secret)
        .sign(message)
        .to_bytes()
        .to_vec()
}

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

#[cfg(feature = "pq-seal")]
mod slh {
    //! Deterministic FIPS 205 SLH-DSA-SHA2-128s signing for the recorded vectors.

    use fips205::slh_dsa_sha2_128s::{KG, N, PrivateKey};
    use fips205::traits::{KeyGen, SerDes, Signer};
    use fips205::{CryptoRng, RngCore, RngError};

    /// Deterministic signing draws no randomness; any draw is a test failure.
    struct NoRandomness;

    impl RngCore for NoRandomness {
        fn next_u32(&mut self) -> u32 {
            unreachable!("deterministic SLH-DSA signing draws no randomness")
        }
        fn next_u64(&mut self) -> u64 {
            unreachable!("deterministic SLH-DSA signing draws no randomness")
        }
        fn fill_bytes(&mut self, _dest: &mut [u8]) {
            unreachable!("deterministic SLH-DSA signing draws no randomness")
        }
        fn try_fill_bytes(&mut self, _dest: &mut [u8]) -> Result<(), RngError> {
            unreachable!("deterministic SLH-DSA signing draws no randomness")
        }
    }

    impl CryptoRng for NoRandomness {}

    /// FIPS 205 Algorithm 21 from the three seeds; returns `(PK, SK)` encodings.
    pub fn keygen(seeds: [[u8; N]; 3]) -> (Vec<u8>, Vec<u8>) {
        let (public, private) = KG::keygen_from_seed(&seeds[0], &seeds[1], &seeds[2]);
        (public.into_bytes().to_vec(), private.into_bytes().to_vec())
    }

    /// FIPS 205 Algorithm 22 deterministic variant (`opt_rand = PK.seed`).
    pub fn sign(private: &[u8], message: &[u8], ctx: &[u8]) -> Vec<u8> {
        PrivateKey::try_from_bytes(private.try_into().unwrap())
            .unwrap()
            .try_sign_with_rng(&mut NoRandomness, message, ctx, false)
            .unwrap()
            .to_vec()
    }
}

struct SealParts {
    alg: SealAlgorithm,
    pubkey: Vec<u8>,
    sealed_at: &'static str,
}

impl SealParts {
    fn preimage(&self, bundle: &str) -> String {
        let summary = compute_root_digest(bundle).unwrap();
        build_seal_preimage(
            &summary.bundle_sha256,
            &summary.root_digest_sha256,
            self.alg,
            &compute_key_id(self.alg, &self.pubkey),
            self.sealed_at,
        )
    }

    fn seal(&self, bundle: &str, signature: &[u8], note: &str) -> ArchiveSeal {
        let summary = compute_root_digest(bundle).unwrap();
        ArchiveSeal {
            seal_version: SEAL_VERSION.to_owned(),
            bundle_sha256: summary.bundle_sha256,
            root_digest_sha256: summary.root_digest_sha256,
            preimage_version: PREIMAGE_VERSION.to_owned(),
            alg: self.alg,
            key_id: compute_key_id(self.alg, &self.pubkey),
            pubkey_b64: encode_base64(&self.pubkey),
            signature_b64: encode_base64(signature),
            sealed_at: self.sealed_at.to_owned(),
            signer_note: Some(note.to_owned()),
            time_anchor: None,
        }
    }
}

const TEST_KEY_NOTE: &str =
    "Public test key from archive-seal-crypto-vectors; never use it to seal real records.";

fn seal_value(seal: &ArchiveSeal) -> Value {
    serde_json::to_value(seal).unwrap()
}

fn negative(
    id: &str,
    alg: SealAlgorithm,
    requires: Option<&str>,
    mutation: &str,
    structural_error: Option<SealError>,
    crypto_error: Option<SealError>,
    seal: &ArchiveSeal,
) -> Value {
    json!({
        "id": id,
        "alg": alg.as_str(),
        "requires_feature": requires,
        "mutation": mutation,
        "expected_structural_error": structural_error.map(SealError::code),
        "expected_cryptographic_error": crypto_error.map(SealError::code),
        "seal": seal_value(seal),
    })
}

fn flip_bit(bytes: &[u8], index: usize) -> Vec<u8> {
    let mut flipped = bytes.to_vec();
    flipped[index] ^= 0x01;
    flipped
}

/// Add the Ed25519 group order L to the little-endian scalar S (bytes 32..64) without reduction.
fn non_canonical_s(signature: &[u8]) -> Vec<u8> {
    const L: [u8; 32] = [
        0xed, 0xd3, 0xf5, 0x5c, 0x1a, 0x63, 0x12, 0x58, 0xd6, 0x9c, 0xf7, 0xa2, 0xde, 0xf9, 0xde,
        0x14, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x10,
    ];
    let mut out = signature.to_vec();
    let mut carry = 0u16;
    for index in 0..32 {
        let sum = u16::from(out[32 + index]) + u16::from(L[index]) + carry;
        out[32 + index] = (sum & 0xff) as u8;
        carry = sum >> 8;
    }
    assert_eq!(carry, 0, "S + L must fit in 256 bits");
    out
}

/// First 32-byte encoding `[i, 0, ..., 0]` that does not decode to a curve point.
fn undecodable_ed25519_key() -> Vec<u8> {
    (2u8..=255)
        .map(|first| {
            let mut key = [0u8; 32];
            key[0] = first;
            key
        })
        .find(|key| ed25519_dalek::VerifyingKey::from_bytes(key).is_err())
        .expect("an undecodable y coordinate exists")
        .to_vec()
}

struct Generated {
    keys: Map<String, Value>,
    positive: Vec<Value>,
    negative: Vec<Value>,
}

fn generate() -> Generated {
    let bundle = bundle();
    let summary = compute_root_digest(&bundle).unwrap();
    let mut keys = Map::new();
    let mut positive = Vec::new();
    let mut negatives = Vec::new();

    // ---- Ed25519 ----
    let ed_a_label = seed_label("ed25519 key A");
    let ed_b_label = seed_label("ed25519 key B");
    let ed_a = seed(&ed_a_label);
    let ed_b = seed(&ed_b_label);
    keys.insert(
        "ed25519_a".into(),
        json!({"alg":"ed25519","requires_feature":null,
            "derivation": format!("ed25519_secret = SHA-256(ASCII {ed_a_label:?})"),
            "ed25519_secret_hex": hex(&ed_a),
            "pubkey_b64": encode_base64(&ed25519_public(&ed_a))}),
    );
    keys.insert(
        "ed25519_b".into(),
        json!({"alg":"ed25519","requires_feature":null,
            "derivation": format!("ed25519_secret = SHA-256(ASCII {ed_b_label:?})"),
            "ed25519_secret_hex": hex(&ed_b),
            "pubkey_b64": encode_base64(&ed25519_public(&ed_b))}),
    );
    let ed_parts = SealParts {
        alg: SealAlgorithm::Ed25519,
        pubkey: ed25519_public(&ed_a),
        sealed_at: SEALED_AT,
    };
    let ed_preimage = ed_parts.preimage(&bundle);
    let ed_sig = ed25519_sign(&ed_a, ed_preimage.as_bytes());
    let ed_seal = ed_parts.seal(&bundle, &ed_sig, TEST_KEY_NOTE);
    positive.push(json!({
        "id": "ed25519-seal",
        "alg": "ed25519",
        "requires_feature": null,
        "key": "ed25519_a",
        "signing": "Ed25519 (RFC 8032, pure) over the exact ASCII preimage bytes",
        "preimage_utf8": ed_preimage,
        "preimage_sha256": compute_seal_preimage_sha256(&ed_preimage),
        "seal": seal_value(&ed_seal),
    }));

    negatives.push(negative(
        "ed25519-signature-bit-flip",
        SealAlgorithm::Ed25519,
        None,
        "positive ed25519-seal with bit 0 of signature byte 0 flipped",
        None,
        Some(SealError::CryptographicVerificationFailed),
        &ed_parts.seal(&bundle, &flip_bit(&ed_sig, 0), TEST_KEY_NOTE),
    ));
    let wrong_key = SealParts {
        alg: SealAlgorithm::Ed25519,
        pubkey: ed25519_public(&ed_b),
        sealed_at: SEALED_AT,
    };
    negatives.push(negative(
        "ed25519-wrong-key",
        SealAlgorithm::Ed25519,
        None,
        "signature by key A over the preimage naming key A, presented with key B and key B's key_id",
        None,
        Some(SealError::CryptographicVerificationFailed),
        &wrong_key.seal(&bundle, &ed_sig, TEST_KEY_NOTE),
    ));
    let altered = SealParts {
        alg: SealAlgorithm::Ed25519,
        pubkey: ed25519_public(&ed_a),
        sealed_at: ALTERED_SEALED_AT,
    };
    negatives.push(negative(
        "ed25519-altered-sealed-at",
        SealAlgorithm::Ed25519,
        None,
        "positive ed25519-seal signature with sealed_at changed after signing",
        None,
        Some(SealError::CryptographicVerificationFailed),
        &altered.seal(&bundle, &ed_sig, TEST_KEY_NOTE),
    ));
    negatives.push(negative(
        "ed25519-non-canonical-s",
        SealAlgorithm::Ed25519,
        None,
        "positive ed25519-seal with the group order L added to S (non-canonical scalar)",
        None,
        Some(SealError::CryptographicVerificationFailed),
        &ed_parts.seal(&bundle, &non_canonical_s(&ed_sig), TEST_KEY_NOTE),
    ));
    let mut identity = [0u8; 32];
    identity[0] = 1;
    let small_order = SealParts {
        alg: SealAlgorithm::Ed25519,
        pubkey: identity.to_vec(),
        sealed_at: SEALED_AT,
    };
    let mut identity_sig = [0u8; 64];
    identity_sig[0] = 1;
    negatives.push(negative(
        "ed25519-small-order-key",
        SealAlgorithm::Ed25519,
        None,
        "identity point public key with signature R = identity, S = 0; accepted by cofactorless non-strict checks for any message, rejected by verify_strict",
        None,
        Some(SealError::CryptographicVerificationFailed),
        &small_order.seal(&bundle, &identity_sig, TEST_KEY_NOTE),
    ));
    let malformed = SealParts {
        alg: SealAlgorithm::Ed25519,
        pubkey: undecodable_ed25519_key(),
        sealed_at: SEALED_AT,
    };
    negatives.push(negative(
        "ed25519-undecodable-key",
        SealAlgorithm::Ed25519,
        None,
        "32-byte public key whose y coordinate has no curve point",
        None,
        Some(SealError::MalformedPublicKey),
        &malformed.seal(&bundle, &ed_sig, TEST_KEY_NOTE),
    ));
    negatives.push(negative(
        "ed25519-truncated-signature",
        SealAlgorithm::Ed25519,
        None,
        "positive ed25519-seal signature truncated to 63 bytes",
        Some(SealError::InvalidSignatureLength),
        None,
        &ed_parts.seal(&bundle, &ed_sig[..63], TEST_KEY_NOTE),
    ));

    #[cfg(feature = "pq-seal")]
    generate_pq(&bundle, &mut keys, &mut positive, &mut negatives);

    let _ = summary;
    Generated {
        keys,
        positive,
        negative: negatives,
    }
}

#[cfg(feature = "pq-seal")]
fn generate_pq(
    bundle: &str,
    keys: &mut Map<String, Value>,
    positive: &mut Vec<Value>,
    negatives: &mut Vec<Value>,
) {
    // ---- ML-DSA-65 (FIPS 204, pure, empty context) ----
    let ml_label = seed_label("ml-dsa-65 seed A");
    let ml_seed = seed(&ml_label);
    keys.insert(
        "ml_dsa_65_a".into(),
        json!({"alg":"ml-dsa-65","requires_feature":PQ,
            "derivation": format!("ml_dsa_65_seed_xi = SHA-256(ASCII {ml_label:?}); FIPS 204 ML-DSA.KeyGen_internal(xi)"),
            "ml_dsa_65_seed_hex": hex(&ml_seed),
            "pubkey_b64": encode_base64(&pq::public(&ml_seed))}),
    );
    let ml_parts = SealParts {
        alg: SealAlgorithm::MlDsa65,
        pubkey: pq::public(&ml_seed),
        sealed_at: SEALED_AT,
    };
    let ml_preimage = ml_parts.preimage(bundle);
    let ml_sig = pq::sign(&ml_seed, ml_preimage.as_bytes(), b"");
    positive.push(json!({
        "id": "ml-dsa-65-seal",
        "alg": "ml-dsa-65",
        "requires_feature": PQ,
        "key": "ml_dsa_65_a",
        "signing": "FIPS 204 ML-DSA-65 pure ML-DSA.Sign, deterministic variant (rnd = 32 zero bytes), empty ctx, over the exact ASCII preimage bytes",
        "preimage_utf8": ml_preimage,
        "preimage_sha256": compute_seal_preimage_sha256(&ml_preimage),
        "seal": seal_value(&ml_parts.seal(bundle, &ml_sig, TEST_KEY_NOTE)),
    }));
    negatives.push(negative(
        "ml-dsa-65-signature-bit-flip",
        SealAlgorithm::MlDsa65,
        Some(PQ),
        "positive ml-dsa-65-seal with bit 0 of signature byte 0 flipped",
        None,
        Some(SealError::CryptographicVerificationFailed),
        &ml_parts.seal(bundle, &flip_bit(&ml_sig, 0), TEST_KEY_NOTE),
    ));
    negatives.push(negative(
        "ml-dsa-65-wrong-context",
        SealAlgorithm::MlDsa65,
        Some(PQ),
        "ML-DSA-65 signature over the preimage made with ctx = ASCII \"agentciv\" instead of the empty ctx",
        None,
        Some(SealError::CryptographicVerificationFailed),
        &ml_parts.seal(
            bundle,
            &pq::sign(&ml_seed, ml_preimage.as_bytes(), b"agentciv"),
            TEST_KEY_NOTE,
        ),
    ));

    // ---- RFC 10073 id-MLDSA65-Ed25519-SHA512 ----
    let c_ml_label = seed_label("composite ml-dsa-65 seed A");
    let c_ed_label = seed_label("composite ed25519 key A");
    let c_ml = seed(&c_ml_label);
    let c_ed = seed(&c_ed_label);
    let c_ml_pk = pq::public(&c_ml);
    let c_ed_pk = ed25519_public(&c_ed);
    let composite_pk = [c_ml_pk.as_slice(), c_ed_pk.as_slice()].concat();
    keys.insert(
        "composite_a".into(),
        json!({"alg":"ed25519+ml-dsa-65","requires_feature":PQ,
            "derivation": format!("ml_dsa_65_seed_xi = SHA-256(ASCII {c_ml_label:?}); ed25519_secret = SHA-256(ASCII {c_ed_label:?}); RFC 10073 private key = ml_dsa_65_seed_xi || ed25519_secret"),
            "ml_dsa_65_seed_hex": hex(&c_ml),
            "ed25519_secret_hex": hex(&c_ed),
            "rfc10073_private_key_hex": hex(&[c_ml, c_ed].concat()),
            "pubkey_layout": "ml_dsa_65_pk (1952 B) || ed25519_pk (32 B)",
            "pubkey_b64": encode_base64(&composite_pk)}),
    );
    let c_parts = SealParts {
        alg: SealAlgorithm::Ed25519MlDsa65,
        pubkey: composite_pk,
        sealed_at: SEALED_AT,
    };
    let c_preimage = c_parts.preimage(bundle);
    let representative = composite_message_representative(c_preimage.as_bytes(), b"").unwrap();
    let c_ml_sig = pq::sign(
        &c_ml,
        &representative,
        COMPOSITE_LABEL_MLDSA65_ED25519_SHA512,
    );
    let c_ed_sig = ed25519_sign(&c_ed, &representative);
    let c_sig = [c_ml_sig.as_slice(), c_ed_sig.as_slice()].concat();
    positive.push(json!({
        "id": "ed25519+ml-dsa-65-seal",
        "alg": "ed25519+ml-dsa-65",
        "requires_feature": PQ,
        "key": "composite_a",
        "signing": "RFC 10073 Composite-ML-DSA id-MLDSA65-Ed25519-SHA512 Sign with M = exact ASCII preimage and empty ctx: M' = Prefix || Label || 0x00 || SHA-512(M); ML-DSA-65 deterministic Sign(M', ctx = Label); Ed25519 Sign(M'); signature = ml_dsa_65_sig (3309 B) || ed25519_sig (64 B)",
        "preimage_utf8": c_preimage,
        "preimage_sha256": compute_seal_preimage_sha256(&c_preimage),
        "message_representative_hex": hex(&representative),
        "seal": seal_value(&c_parts.seal(bundle, &c_sig, TEST_KEY_NOTE)),
    }));
    negatives.push(negative(
        "ed25519+ml-dsa-65-ml-dsa-component-bit-flip",
        SealAlgorithm::Ed25519MlDsa65,
        Some(PQ),
        "positive composite seal with bit 0 of signature byte 0 (ML-DSA component) flipped; Ed25519 component still valid",
        None,
        Some(SealError::CryptographicVerificationFailed),
        &c_parts.seal(bundle, &flip_bit(&c_sig, 0), TEST_KEY_NOTE),
    ));
    negatives.push(negative(
        "ed25519+ml-dsa-65-ed25519-component-bit-flip",
        SealAlgorithm::Ed25519MlDsa65,
        Some(PQ),
        "positive composite seal with bit 0 of signature byte 3309 (Ed25519 component) flipped; ML-DSA component still valid",
        None,
        Some(SealError::CryptographicVerificationFailed),
        &c_parts.seal(bundle, &flip_bit(&c_sig, 3309), TEST_KEY_NOTE),
    ));
    // Swapped order: a signer that used the superseded Ed25519-first layout for both the key
    // and the signature (still over the RFC 10073 M'). key_id is computed over the swapped key.
    let swapped = SealParts {
        alg: SealAlgorithm::Ed25519MlDsa65,
        pubkey: [c_ed_pk.as_slice(), c_ml_pk.as_slice()].concat(),
        sealed_at: SEALED_AT,
    };
    let swapped_rep =
        composite_message_representative(swapped.preimage(bundle).as_bytes(), b"").unwrap();
    let swapped_sig = [
        ed25519_sign(&c_ed, &swapped_rep),
        pq::sign(&c_ml, &swapped_rep, COMPOSITE_LABEL_MLDSA65_ED25519_SHA512),
    ]
    .concat();
    negatives.push(negative(
        "ed25519+ml-dsa-65-swapped-component-order",
        SealAlgorithm::Ed25519MlDsa65,
        Some(PQ),
        "otherwise valid component signatures over M' serialized Ed25519-first (ed25519_pk || ml_dsa_65_pk and ed25519_sig || ml_dsa_65_sig), the superseded draft layout",
        None,
        Some(SealError::CryptographicVerificationFailed),
        &swapped.seal(bundle, &swapped_sig, TEST_KEY_NOTE),
    ));
    let direct_sig = [
        pq::sign(&c_ml, c_preimage.as_bytes(), b""),
        ed25519_sign(&c_ed, c_preimage.as_bytes()),
    ]
    .concat();
    negatives.push(negative(
        "ed25519+ml-dsa-65-missing-message-representative",
        SealAlgorithm::Ed25519MlDsa65,
        Some(PQ),
        "both components sign the raw preimage directly (no Prefix, Label, or SHA-512 pre-hash; ML-DSA ctx empty) in the correct ML-DSA-first order",
        None,
        Some(SealError::CryptographicVerificationFailed),
        &c_parts.seal(bundle, &direct_sig, TEST_KEY_NOTE),
    ));
    negatives.push(negative(
        "ed25519+ml-dsa-65-truncated-signature",
        SealAlgorithm::Ed25519MlDsa65,
        Some(PQ),
        "positive composite seal signature truncated by one byte (3372 bytes)",
        Some(SealError::InvalidSignatureLength),
        None,
        &c_parts.seal(bundle, &c_sig[..c_sig.len() - 1], TEST_KEY_NOTE),
    ));
    let stripped = SealParts {
        alg: SealAlgorithm::MlDsa65,
        pubkey: c_ml_pk.clone(),
        sealed_at: SEALED_AT,
    };
    let stripped_rep =
        composite_message_representative(stripped.preimage(bundle).as_bytes(), b"").unwrap();
    negatives.push(negative(
        "ed25519+ml-dsa-65-component-stripped-to-ml-dsa-65",
        SealAlgorithm::MlDsa65,
        Some(PQ),
        "the composite key's ML-DSA component signs M' for a standalone ml-dsa-65 preimage with ctx = Label; a standalone ml-dsa-65 verifier uses an empty ctx and the raw preimage, so the stripped component does not verify",
        None,
        Some(SealError::CryptographicVerificationFailed),
        &stripped.seal(
            bundle,
            &pq::sign(&c_ml, &stripped_rep, COMPOSITE_LABEL_MLDSA65_ED25519_SHA512),
            TEST_KEY_NOTE,
        ),
    ));
    generate_slh(bundle, keys, positive, negatives);
}

#[cfg(feature = "pq-seal")]
fn generate_slh(
    bundle: &str,
    keys: &mut Map<String, Value>,
    positive: &mut Vec<Value>,
    negatives: &mut Vec<Value>,
) {
    use fips205::slh_dsa_sha2_128s::N;
    // ---- FIPS 205 SLH-DSA-SHA2-128s (pure, empty context) ----
    let derive = |name: &str| {
        let labels = ["SK.seed", "SK.prf", "PK.seed"]
            .map(|part| seed_label(&format!("slh-dsa-sha2-128s key {name} {part}")));
        let seeds = labels.clone().map(|label| {
            let mut part = [0u8; N];
            part.copy_from_slice(&seed(&label)[..N]);
            part
        });
        let (public, private) = slh::keygen(seeds);
        (labels, public, private)
    };
    let (a_labels, a_pk, a_sk) = derive("A");
    let (b_labels, b_pk, b_sk) = derive("B");
    for (name, labels, public, private) in [
        ("slh_dsa_sha2_128s_a", &a_labels, &a_pk, &a_sk),
        ("slh_dsa_sha2_128s_b", &b_labels, &b_pk, &b_sk),
    ] {
        keys.insert(
            name.into(),
            json!({"alg":"slh-dsa-sha2-128s","requires_feature":PQ,
                "derivation": format!(
                    "SK.seed = SHA-256(ASCII {:?})[0..16]; SK.prf = SHA-256(ASCII {:?})[0..16]; PK.seed = SHA-256(ASCII {:?})[0..16]; FIPS 205 slh_keygen_internal(SK.seed, SK.prf, PK.seed)",
                    labels[0], labels[1], labels[2]),
                "fips205_private_key_hex": hex(private),
                "private_key_layout": "SK.seed (16 B) || SK.prf (16 B) || PK.seed (16 B) || PK.root (16 B)",
                "pubkey_layout": "PK.seed (16 B) || PK.root (16 B)",
                "pubkey_b64": encode_base64(public)}),
        );
    }
    let parts = SealParts {
        alg: SealAlgorithm::SlhDsaSha2_128s,
        pubkey: a_pk.clone(),
        sealed_at: SEALED_AT,
    };
    let preimage = parts.preimage(bundle);
    let signature = slh::sign(&a_sk, preimage.as_bytes(), b"");
    positive.push(json!({
        "id": "slh-dsa-sha2-128s-seal",
        "alg": "slh-dsa-sha2-128s",
        "requires_feature": PQ,
        "key": "slh_dsa_sha2_128s_a",
        "signing": "FIPS 205 SLH-DSA-SHA2-128s pure slh_sign (Algorithm 22), deterministic variant (opt_rand = PK.seed), empty ctx, so M' = 0x00 || 0x00 || M over the exact ASCII preimage bytes",
        "preimage_utf8": preimage,
        "preimage_sha256": compute_seal_preimage_sha256(&preimage),
        "seal": seal_value(&parts.seal(bundle, &signature, TEST_KEY_NOTE)),
    }));
    // FIPS 205 Section 9.2 layout for n = 16, k = 14, a = 12, d = 7, h' = 9, len = 35:
    // R (16 B) || SIG_FORS (k (1 + a) n = 2912 B) || SIG_HT (d layers of (len + h') n = 704 B).
    const FORS_START: usize = 16;
    const HT_START: usize = FORS_START + 2912;
    const LAYER_BYTES: usize = 704;
    let mut flips = vec![
        ("randomizer", 0, "byte 0 (randomizer R)".to_owned()),
        (
            "fors",
            FORS_START + 1456,
            "byte 1472 (inside SIG_FORS)".to_owned(),
        ),
    ];
    for layer in 0..7 {
        let index = HT_START + layer * LAYER_BYTES + 352;
        flips.push((
            [
                "ht-layer-0",
                "ht-layer-1",
                "ht-layer-2",
                "ht-layer-3",
                "ht-layer-4",
                "ht-layer-5",
                "ht-layer-6",
            ][layer],
            index,
            format!("byte {index} (inside hypertree layer {layer} of 7)"),
        ));
    }
    for (region, index, where_) in flips {
        negatives.push(negative(
            &format!("slh-dsa-sha2-128s-{region}-bit-flip"),
            SealAlgorithm::SlhDsaSha2_128s,
            Some(PQ),
            &format!("positive slh-dsa-sha2-128s-seal with bit 0 of signature {where_} flipped"),
            None,
            Some(SealError::CryptographicVerificationFailed),
            &parts.seal(bundle, &flip_bit(&signature, index), TEST_KEY_NOTE),
        ));
    }
    negatives.push(negative(
        "slh-dsa-sha2-128s-wrong-context",
        SealAlgorithm::SlhDsaSha2_128s,
        Some(PQ),
        "SLH-DSA-SHA2-128s signature over the preimage made with ctx = ASCII \"agentciv\" instead of the empty ctx",
        None,
        Some(SealError::CryptographicVerificationFailed),
        &parts.seal(
            bundle,
            &slh::sign(&a_sk, preimage.as_bytes(), b"agentciv"),
            TEST_KEY_NOTE,
        ),
    ));
    let wrong_key = SealParts {
        alg: SealAlgorithm::SlhDsaSha2_128s,
        pubkey: b_pk.clone(),
        sealed_at: SEALED_AT,
    };
    negatives.push(negative(
        "slh-dsa-sha2-128s-wrong-key",
        SealAlgorithm::SlhDsaSha2_128s,
        Some(PQ),
        "signature by key A over the preimage naming key A, presented with key B and key B's key_id",
        None,
        Some(SealError::CryptographicVerificationFailed),
        &wrong_key.seal(bundle, &signature, TEST_KEY_NOTE),
    ));
    let _ = b_sk;
    negatives.push(negative(
        "slh-dsa-sha2-128s-truncated-signature",
        SealAlgorithm::SlhDsaSha2_128s,
        Some(PQ),
        "positive slh-dsa-sha2-128s-seal signature truncated by one byte (7855 bytes)",
        Some(SealError::InvalidSignatureLength),
        None,
        &parts.seal(bundle, &signature[..signature.len() - 1], TEST_KEY_NOTE),
    ));
    let mut extended = signature.clone();
    extended.push(0);
    negatives.push(negative(
        "slh-dsa-sha2-128s-extended-signature",
        SealAlgorithm::SlhDsaSha2_128s,
        Some(PQ),
        "positive slh-dsa-sha2-128s-seal signature with one zero byte appended (7857 bytes)",
        Some(SealError::InvalidSignatureLength),
        None,
        &parts.seal(bundle, &extended, TEST_KEY_NOTE),
    ));
    let ml_label = seed_label("ml-dsa-65 seed A");
    let as_ml = SealParts {
        alg: SealAlgorithm::MlDsa65,
        pubkey: pq::public(&seed(&ml_label)),
        sealed_at: SEALED_AT,
    };
    negatives.push(negative(
        "slh-dsa-sha2-128s-signature-presented-as-ml-dsa-65",
        SealAlgorithm::MlDsa65,
        Some(PQ),
        "the 7856-byte SLH-DSA signature presented under alg ml-dsa-65 with the ml_dsa_65_a key; ML-DSA-65 signatures are 3309 bytes",
        Some(SealError::InvalidSignatureLength),
        None,
        &as_ml.seal(bundle, &signature, TEST_KEY_NOTE),
    ));
    let as_composite = SealParts {
        alg: SealAlgorithm::Ed25519MlDsa65,
        pubkey: a_pk,
        sealed_at: SEALED_AT,
    };
    negatives.push(negative(
        "slh-dsa-sha2-128s-key-presented-as-ed25519+ml-dsa-65",
        SealAlgorithm::Ed25519MlDsa65,
        Some(PQ),
        "the 32-byte SLH-DSA public key presented under alg ed25519+ml-dsa-65; composite public keys are 1984 bytes",
        Some(SealError::InvalidPubkeyLength),
        None,
        &as_composite.seal(bundle, &signature, TEST_KEY_NOTE),
    ));
}

fn recorded() -> Value {
    serde_json::from_str(VECTORS).expect("parse archive-seal-crypto-vectors.json")
}

fn filtered(values: &[Value]) -> Vec<Value> {
    values
        .iter()
        .filter(|value| PQ_SEAL_ENABLED || value["requires_feature"].is_null())
        .cloned()
        .collect()
}

#[test]
fn recorded_vectors_regenerate_byte_for_byte_from_fixed_seeds() {
    let generated = generate();
    let mut file = recorded();
    if std::env::var_os("AGENTCIV_WRITE_SEAL_CRYPTO_VECTORS").is_some() {
        if !PQ_SEAL_ENABLED {
            panic!("write vectors with --features pq-seal");
        }
        file["keys"] = Value::Object(generated.keys.clone());
        file["positive"] = Value::Array(generated.positive.clone());
        file["negative"] = Value::Array(generated.negative.clone());
        let mut text = serde_json::to_string_pretty(&file).unwrap();
        text.push('\n');
        fs::write(VECTORS_PATH, text).unwrap();
    }
    assert_eq!(file["format"], FORMAT);
    let recorded_keys: Vec<Value> = file["keys"]
        .as_object()
        .unwrap()
        .iter()
        .map(|(name, value)| json!({"name": name, "value": value, "requires_feature": value["requires_feature"]}))
        .collect();
    let generated_keys: Vec<Value> = generated
        .keys
        .iter()
        .map(|(name, value)| json!({"name": name, "value": value, "requires_feature": value["requires_feature"]}))
        .collect();
    assert_eq!(filtered(&recorded_keys), generated_keys);
    assert_eq!(
        filtered(file["positive"].as_array().unwrap()),
        generated.positive
    );
    assert_eq!(
        filtered(file["negative"].as_array().unwrap()),
        generated.negative
    );
    if PQ_SEAL_ENABLED {
        assert_eq!(file["positive"].as_array().unwrap().len(), 4);
        assert_eq!(file["negative"].as_array().unwrap().len(), 30);
    }
}

#[test]
fn recorded_positive_seals_verify_and_report_scope_honestly() {
    let bundle = bundle();
    for vector in recorded()["positive"].as_array().unwrap() {
        let seal_json = vector["seal"].to_string();
        let structural = inspect_seal_envelope(&bundle, &seal_json).unwrap();
        assert_eq!(structural.cryptographic_verification, "not_attempted");
        assert!(!structural.cryptographic_signature_verified);
        assert_eq!(
            compute_seal_preimage_sha256(vector["preimage_utf8"].as_str().unwrap()),
            vector["preimage_sha256"].as_str().unwrap()
        );

        let report = inspect_seal_with_verifier(&bundle, &seal_json, &DefaultSealVerifier).unwrap();
        assert!(report.structural_checks_passed);
        assert_eq!(report.pq_seal_feature_enabled, PQ_SEAL_ENABLED);
        if vector["requires_feature"].is_null() || PQ_SEAL_ENABLED {
            assert_eq!(
                report.cryptographic_verification, "verified",
                "{}",
                vector["id"]
            );
            assert!(report.cryptographic_signature_verified);
            assert_eq!(report.cryptographic_verification_error, None);
            assert_eq!(report.verification_scope, "structural_digest_and_signature");
            assert_eq!(report.source_authenticity, "key_possession_verified_only");
            assert!(!report.authority_transferred);
            assert!(!report.time_anchor_cryptographically_verified);
            let verified = verify_seal_envelope(&bundle, &seal_json, &DefaultSealVerifier).unwrap();
            assert_eq!(verified, report);
        } else {
            assert_eq!(report.cryptographic_verification, "unsupported_algorithm");
            assert_eq!(
                report.cryptographic_verification_error.as_deref(),
                Some("unsupported_algorithm")
            );
            assert!(!report.cryptographic_signature_verified);
            assert_eq!(report.verification_scope, "structural_and_digest_only");
            assert_eq!(report.source_authenticity, "unverified");
            assert_eq!(
                verify_seal_envelope(&bundle, &seal_json, &DefaultSealVerifier),
                Err(SealError::UnsupportedAlgorithm)
            );
        }
    }
}

#[test]
fn recorded_negative_seals_fail_with_their_specific_codes() {
    let bundle = bundle();
    for vector in recorded()["negative"].as_array().unwrap() {
        let id = vector["id"].as_str().unwrap();
        let seal_json = vector["seal"].to_string();
        if let Some(code) = vector["expected_structural_error"].as_str() {
            assert_eq!(
                inspect_seal_with_verifier(&bundle, &seal_json, &DefaultSealVerifier)
                    .unwrap_err()
                    .code(),
                code,
                "{id}"
            );
            continue;
        }
        let expected = if vector["requires_feature"].is_null() || PQ_SEAL_ENABLED {
            vector["expected_cryptographic_error"].as_str().unwrap()
        } else {
            "unsupported_algorithm"
        };
        let report = inspect_seal_with_verifier(&bundle, &seal_json, &DefaultSealVerifier).unwrap();
        assert!(report.structural_checks_passed, "{id}");
        assert!(!report.cryptographic_signature_verified, "{id}");
        assert_eq!(
            report.cryptographic_verification_error.as_deref(),
            Some(expected),
            "{id}"
        );
        assert_eq!(
            report.cryptographic_verification,
            if expected == "unsupported_algorithm" {
                "unsupported_algorithm"
            } else {
                "failed"
            },
            "{id}"
        );
        assert_eq!(report.verification_scope, "structural_and_digest_only");
        assert_eq!(report.source_authenticity, "unverified");
        assert_eq!(
            verify_seal_envelope(&bundle, &seal_json, &DefaultSealVerifier)
                .unwrap_err()
                .code(),
            expected,
            "{id}"
        );
    }
}

#[test]
fn rfc8032_section_7_1_known_answers_verify_strictly_and_reject_tampering() {
    let vectors = recorded();
    let tests = vectors["rfc8032_ed25519"]["tests"].as_array().unwrap();
    assert_eq!(tests.len(), 3);
    for test in tests {
        let secret: [u8; 32] = unhex(test["secret_key_hex"].as_str().unwrap())
            .try_into()
            .unwrap();
        let public = unhex(test["public_key_hex"].as_str().unwrap());
        let message = unhex(test["message_hex"].as_str().unwrap());
        let signature = unhex(test["signature_hex"].as_str().unwrap());
        assert_eq!(ed25519_public(&secret), public);
        assert_eq!(ed25519_sign(&secret, &message), signature);
        assert_eq!(verify_ed25519(&public, &message, &signature), Ok(()));
        assert_eq!(
            DefaultSealVerifier.verify(SealAlgorithm::Ed25519, &public, &message, &signature),
            Ok(())
        );
        let mut tampered = message.clone();
        tampered.push(0);
        assert_eq!(
            verify_ed25519(&public, &tampered, &signature),
            Err(SealError::CryptographicVerificationFailed)
        );
        assert_eq!(
            verify_ed25519(&public, &message, &flip_bit(&signature, 63)),
            Err(SealError::CryptographicVerificationFailed)
        );
    }
}

#[test]
fn ed25519_verifier_rejects_wrong_lengths_and_undecodable_keys() {
    let secret = seed("length test");
    let public = ed25519_public(&secret);
    let signature = ed25519_sign(&secret, b"m");
    assert_eq!(
        verify_ed25519(&public[..31], b"m", &signature),
        Err(SealError::InvalidPubkeyLength)
    );
    assert_eq!(
        verify_ed25519(&public, b"m", &signature[..63]),
        Err(SealError::InvalidSignatureLength)
    );
    assert_eq!(
        verify_ed25519(&undecodable_ed25519_key(), b"m", &signature),
        Err(SealError::MalformedPublicKey)
    );
    assert_eq!(
        verify_ed25519(&public, b"m", &non_canonical_s(&signature)),
        Err(SealError::CryptographicVerificationFailed)
    );
}

#[test]
fn composite_message_representative_matches_rfc10073_construction() {
    let message = [0u8, 1, 2, 3, 4, 5, 6, 7, 8, 9];
    let empty = composite_message_representative(&message, b"").unwrap();
    assert_eq!(
        hex(COMPOSITE_PREFIX),
        "436f6d706f73697465416c676f726974686d5369676e61747572657332303235"
    );
    assert_eq!(&empty[..32], COMPOSITE_PREFIX);
    assert_eq!(&empty[32..62], COMPOSITE_LABEL_MLDSA65_ED25519_SHA512);
    assert_eq!(empty[62], 0);
    // RFC 10073 Appendix D: PH(M) for M = 00..09 with SHA-512.
    assert_eq!(
        hex(&empty[63..]),
        "0f89ee1fcb7b0a4f7809d1267a029719004c5a5e5ec323a7c3523a20974f9a3f202f56fadba4cd9e8d654ab9f2e96dc5c795ea176fa20ede8d854c342f903533"
    );
    assert_eq!(empty.len(), 32 + 30 + 1 + 64);

    let ctx = unhex("0813061205162623");
    let with_ctx = composite_message_representative(&message, &ctx).unwrap();
    assert_eq!(with_ctx[62], 8);
    assert_eq!(&with_ctx[63..71], ctx.as_slice());
    assert_eq!(&with_ctx[71..], &empty[63..]);

    assert_eq!(
        composite_message_representative(&message, &[0u8; 255])
            .unwrap()
            .len(),
        32 + 30 + 1 + 255 + 64
    );
    assert_eq!(
        composite_message_representative(&message, &[0u8; 256]),
        Err(SealError::InvalidContextLength)
    );
    assert_eq!(
        SealError::InvalidContextLength.to_string(),
        "invalid_context_length"
    );
    assert_eq!(
        SealError::MalformedPublicKey.to_string(),
        "malformed_public_key"
    );
}

#[test]
fn pq_algs_follow_the_feature() {
    let verifier = DefaultSealVerifier;
    for alg in [
        SealAlgorithm::MlDsa65,
        SealAlgorithm::Ed25519MlDsa65,
        SealAlgorithm::SlhDsaSha2_128s,
    ] {
        let result = verifier.verify(
            alg,
            &vec![0u8; alg.pubkey_len()],
            b"m",
            &vec![0u8; alg.signature_len()],
        );
        if PQ_SEAL_ENABLED {
            assert_eq!(result, Err(SealError::CryptographicVerificationFailed));
        } else {
            assert_eq!(result, Err(SealError::UnsupportedAlgorithm));
        }
    }
}

#[cfg(feature = "pq-seal")]
mod rfc10073 {
    use super::*;
    use agentciv_archive::decode_base64_canonical;
    use agentciv_archive::seal_crypto::{verify_composite_mldsa65_ed25519, verify_ml_dsa_65};

    fn kat(tc_id: &str) -> (Vec<u8>, Vec<u8>, Value) {
        let vectors = recorded();
        let section = &vectors["rfc10073_appendix_e"];
        let message = decode_base64_canonical(section["m"].as_str().unwrap()).unwrap();
        let ctx = decode_base64_canonical(section["ctx"].as_str().unwrap()).unwrap();
        let test = section["tests"]
            .as_array()
            .unwrap()
            .iter()
            .find(|test| test["tcId"] == tc_id)
            .unwrap()
            .clone();
        (message, ctx, test)
    }

    fn b64(test: &Value, field: &str) -> Vec<u8> {
        decode_base64_canonical(test[field].as_str().unwrap()).unwrap()
    }

    #[test]
    fn appendix_e_composite_kat_verifies_with_and_without_context() {
        let (message, ctx, test) = kat("id-MLDSA65-Ed25519-SHA512");
        let pk = b64(&test, "pk");
        let sk = b64(&test, "sk");
        let s = b64(&test, "s");
        let s_ctx = b64(&test, "sWithContext");
        assert_eq!((pk.len(), sk.len(), s.len()), (1984, 64, 3373));
        assert_eq!(
            message,
            b"The quick brown fox jumps over the lazy dog.".to_vec()
        );

        assert_eq!(
            verify_composite_mldsa65_ed25519(&pk, &message, b"", &s),
            Ok(())
        );
        assert_eq!(
            verify_composite_mldsa65_ed25519(&pk, &message, &ctx, &s_ctx),
            Ok(())
        );
        // The seal verifier uses the empty application context.
        assert_eq!(
            DefaultSealVerifier.verify(SealAlgorithm::Ed25519MlDsa65, &pk, &message, &s),
            Ok(())
        );
        // Context binding: each signature fails under the other context.
        assert_eq!(
            verify_composite_mldsa65_ed25519(&pk, &message, &ctx, &s),
            Err(SealError::CryptographicVerificationFailed)
        );
        assert_eq!(
            verify_composite_mldsa65_ed25519(&pk, &message, b"", &s_ctx),
            Err(SealError::CryptographicVerificationFailed)
        );

        // The RFC private key (ML-DSA seed || Ed25519 secret) reproduces the public key, and
        // our deterministic composite signing over the KAT message verifies under it.
        let ml_seed: [u8; 32] = sk[..32].try_into().unwrap();
        let ed_secret: [u8; 32] = sk[32..].try_into().unwrap();
        assert_eq!(
            [pq::public(&ml_seed), ed25519_public(&ed_secret)].concat(),
            pk
        );
        let representative = composite_message_representative(&message, b"").unwrap();
        let ours = [
            pq::sign(
                &ml_seed,
                &representative,
                COMPOSITE_LABEL_MLDSA65_ED25519_SHA512,
            ),
            ed25519_sign(&ed_secret, &representative),
        ]
        .concat();
        assert_eq!(
            verify_composite_mldsa65_ed25519(&pk, &message, b"", &ours),
            Ok(())
        );
        // Ed25519 is deterministic, so its component matches the RFC signature byte for byte.
        assert_eq!(&ours[3309..], &s[3309..]);

        // Negative: component order swapped in both key and signature.
        let swapped_pk = [&pk[1952..], &pk[..1952]].concat();
        let swapped_s = [&s[3309..], &s[..3309]].concat();
        assert_eq!(
            verify_composite_mldsa65_ed25519(&swapped_pk, &message, b"", &swapped_s),
            Err(SealError::CryptographicVerificationFailed)
        );
        // Negative: one-bit flips in each component, the key, and the message.
        for index in [0usize, 3308, 3309, 3372] {
            assert_eq!(
                verify_composite_mldsa65_ed25519(&pk, &message, b"", &flip_bit(&s, index)),
                Err(SealError::CryptographicVerificationFailed),
                "signature byte {index}"
            );
        }
        for index in [0usize, 1951, 1952, 1983] {
            assert!(
                verify_composite_mldsa65_ed25519(&flip_bit(&pk, index), &message, b"", &s).is_err(),
                "key byte {index}"
            );
        }
        assert_eq!(
            verify_composite_mldsa65_ed25519(&pk, &flip_bit(&message, 0), b"", &s),
            Err(SealError::CryptographicVerificationFailed)
        );
        // Negative: truncated inputs and oversized context.
        assert_eq!(
            verify_composite_mldsa65_ed25519(&pk, &message, b"", &s[..3372]),
            Err(SealError::InvalidSignatureLength)
        );
        assert_eq!(
            verify_composite_mldsa65_ed25519(&pk[..1983], &message, b"", &s),
            Err(SealError::InvalidPubkeyLength)
        );
        assert_eq!(
            verify_composite_mldsa65_ed25519(&pk, &message, &[0u8; 256], &s),
            Err(SealError::InvalidContextLength)
        );
        // Negative: stripping either component and verifying it standalone fails because both
        // components sign M' (and ML-DSA binds ctx = Label), not the raw message.
        assert_eq!(
            verify_ml_dsa_65(&pk[..1952], &message, b"", &s[..3309]),
            Err(SealError::CryptographicVerificationFailed)
        );
        assert_eq!(
            verify_ed25519(&pk[1952..], &message, &s[3309..]),
            Err(SealError::CryptographicVerificationFailed)
        );
        // The ML-DSA component does verify over M' with ctx = Label (positive control).
        assert_eq!(
            verify_ml_dsa_65(
                &pk[..1952],
                &representative,
                COMPOSITE_LABEL_MLDSA65_ED25519_SHA512,
                &s[..3309]
            ),
            Ok(())
        );
    }

    #[test]
    fn appendix_e_standalone_ml_dsa_65_kat_verifies() {
        let (message, ctx, test) = kat("id-ML-DSA-65");
        let pk = b64(&test, "pk");
        let sk = b64(&test, "sk");
        let s = b64(&test, "s");
        let s_ctx = b64(&test, "sWithContext");
        assert_eq!((pk.len(), sk.len(), s.len()), (1952, 32, 3309));
        let seed: [u8; 32] = sk.as_slice().try_into().unwrap();
        assert_eq!(pq::public(&seed), pk);
        assert_eq!(verify_ml_dsa_65(&pk, &message, b"", &s), Ok(()));
        assert_eq!(verify_ml_dsa_65(&pk, &message, &ctx, &s_ctx), Ok(()));
        assert_eq!(
            DefaultSealVerifier.verify(SealAlgorithm::MlDsa65, &pk, &message, &s),
            Ok(())
        );
        assert_eq!(
            verify_ml_dsa_65(&pk, &message, b"", &s_ctx),
            Err(SealError::CryptographicVerificationFailed)
        );
        assert_eq!(
            verify_ml_dsa_65(&pk, &message, b"", &flip_bit(&s, 100)),
            Err(SealError::CryptographicVerificationFailed)
        );
        assert_eq!(
            verify_ml_dsa_65(&pk, &message, &[0u8; 256], &s),
            Err(SealError::InvalidContextLength)
        );
        assert_eq!(
            verify_ml_dsa_65(&pk[..1951], &message, b"", &s),
            Err(SealError::InvalidPubkeyLength)
        );
        assert_eq!(
            verify_ml_dsa_65(&pk, &message, b"", &s[..3308]),
            Err(SealError::InvalidSignatureLength)
        );
        // A malformed hint encoding (all 0xff tail) fails decoding rather than panicking.
        let mut malformed = s.clone();
        for byte in malformed.iter_mut().skip(3309 - 61) {
            *byte = 0xff;
        }
        assert_eq!(
            verify_ml_dsa_65(&pk, &message, b"", &malformed),
            Err(SealError::CryptographicVerificationFailed)
        );
    }
}

#[test]
fn checked_in_fixture_is_a_real_ed25519_seal() {
    let bundle = bundle();
    let report = inspect_seal_with_verifier(&bundle, FIXTURE_SEAL, &DefaultSealVerifier).unwrap();
    assert_eq!(report.alg, SealAlgorithm::Ed25519);
    assert_eq!(report.cryptographic_verification, "verified");
    assert!(report.cryptographic_signature_verified);
    let fixture: Value = serde_json::from_str(FIXTURE_SEAL).unwrap();
    assert_eq!(fixture, recorded()["positive"][0]["seal"]);
}

#[test]
fn cli_inspect_seal_and_verify_seal_report_cryptographic_status_distinctly() {
    let dir = tempfile::tempdir().unwrap();
    let bundle_path = dir.path().join("bundle.json");
    fs::write(&bundle_path, bundle()).unwrap();
    let bundle_arg = bundle_path.to_str().unwrap();
    let vectors = recorded();

    let write = |name: &str, seal: &Value| {
        let path = dir.path().join(name);
        fs::write(&path, serde_json::to_vec_pretty(seal).unwrap()).unwrap();
        path.to_str().unwrap().to_owned()
    };

    // Verified Ed25519 seal.
    let good = write("good.json", &vectors["positive"][0]["seal"]);
    let result = cli(&["inspect-seal", bundle_arg, &good]);
    assert!(result.status.success(), "{:?}", result.stderr);
    let report: Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(report["structural_checks_passed"], true);
    assert_eq!(report["cryptographic_verification"], "verified");
    assert_eq!(report["cryptographic_signature_verified"], true);
    assert!(report["cryptographic_verification_error"].is_null());
    assert_eq!(
        report["source_authenticity"],
        "key_possession_verified_only"
    );
    assert_eq!(report["authority_transferred"], false);
    let result = cli(&["verify-seal", bundle_arg, &good]);
    assert!(result.status.success(), "{:?}", result.stderr);
    let verified: Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(verified, report);

    // Structurally valid but cryptographically invalid: inspect reports, verify fails.
    let bad = write("bad.json", &vectors["negative"][0]["seal"]);
    let result = cli(&["inspect-seal", bundle_arg, &bad]);
    assert!(result.status.success(), "{:?}", result.stderr);
    let report: Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(report["structural_checks_passed"], true);
    assert_eq!(report["cryptographic_verification"], "failed");
    assert_eq!(report["cryptographic_signature_verified"], false);
    assert_eq!(
        report["cryptographic_verification_error"],
        "cryptographic_verification_failed"
    );
    assert_eq!(report["source_authenticity"], "unverified");
    let result = cli(&["verify-seal", bundle_arg, &bad]);
    assert!(!result.status.success());
    assert!(result.stdout.is_empty());
    assert_eq!(result.stderr, b"cryptographic_verification_failed\n");

    // Composite seal: verified with pq-seal, unsupported without it.
    let composite = write("composite.json", &vectors["positive"][2]["seal"]);
    let result = cli(&["inspect-seal", bundle_arg, &composite]);
    assert!(result.status.success(), "{:?}", result.stderr);
    let report: Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(report["pq_seal_feature_enabled"], PQ_SEAL_ENABLED);
    let result = cli(&["verify-seal", bundle_arg, &composite]);
    if PQ_SEAL_ENABLED {
        assert_eq!(report["cryptographic_verification"], "verified");
        assert!(result.status.success(), "{:?}", result.stderr);
    } else {
        assert_eq!(
            report["cryptographic_verification"],
            "unsupported_algorithm"
        );
        assert_eq!(report["cryptographic_signature_verified"], false);
        assert!(!result.status.success());
        assert_eq!(result.stderr, b"unsupported_algorithm\n");
    }

    // Structural failures still fail both commands before any cryptography.
    let truncated = vectors["negative"]
        .as_array()
        .unwrap()
        .iter()
        .find(|vector| vector["id"] == "ed25519-truncated-signature")
        .unwrap();
    let truncated = write("truncated.json", &truncated["seal"]);
    for command in ["inspect-seal", "verify-seal"] {
        let result = cli(&[command, bundle_arg, &truncated]);
        assert!(!result.status.success());
        assert!(result.stdout.is_empty());
        assert_eq!(result.stderr, b"invalid_signature_length\n");
    }
    let result = cli(&["verify-seal", bundle_arg]);
    assert!(!result.status.success());
}

#[cfg(feature = "pq-seal")]
mod slh_dsa {
    use super::*;
    use agentciv_archive::decode_base64_canonical;
    use agentciv_archive::seal_crypto::verify_slh_dsa_sha2_128s;

    fn positive() -> (Vec<u8>, Vec<u8>, Vec<u8>) {
        let vectors = recorded();
        let vector = vectors["positive"]
            .as_array()
            .unwrap()
            .iter()
            .find(|vector| vector["alg"] == "slh-dsa-sha2-128s")
            .unwrap()
            .clone();
        let seal = &vector["seal"];
        (
            decode_base64_canonical(seal["pubkey_b64"].as_str().unwrap()).unwrap(),
            vector["preimage_utf8"]
                .as_str()
                .unwrap()
                .as_bytes()
                .to_vec(),
            decode_base64_canonical(seal["signature_b64"].as_str().unwrap()).unwrap(),
        )
    }

    #[test]
    fn slh_dsa_verifier_checks_lengths_context_and_message() {
        let (public, message, signature) = positive();
        assert_eq!(
            verify_slh_dsa_sha2_128s(&public, &message, b"", &signature),
            Ok(())
        );
        assert_eq!(
            verify_slh_dsa_sha2_128s(&public[..31], &message, b"", &signature),
            Err(SealError::InvalidPubkeyLength)
        );
        assert_eq!(
            verify_slh_dsa_sha2_128s(&public, &message, b"", &signature[..7855]),
            Err(SealError::InvalidSignatureLength)
        );
        assert_eq!(
            verify_slh_dsa_sha2_128s(&public, &message, &[0u8; 256], &signature),
            Err(SealError::InvalidContextLength)
        );
        assert_eq!(
            verify_slh_dsa_sha2_128s(&public, &message, b"agentciv", &signature),
            Err(SealError::CryptographicVerificationFailed)
        );
        let mut altered = message.clone();
        altered[0] ^= 1;
        assert_eq!(
            verify_slh_dsa_sha2_128s(&public, &altered, b"", &signature),
            Err(SealError::CryptographicVerificationFailed)
        );
    }

    /// Independent check with OpenSSL 3.5 or later, when it is installed: the SLH-DSA vector
    /// verifies through `openssl pkeyutl -verify -rawin` with an RFC 9909 public key, and a
    /// flipped bit does not. Skipped, with a message, when OpenSSL is absent or too old.
    #[test]
    fn slh_dsa_vector_verifies_with_openssl_when_available() {
        let supported = Command::new("openssl")
            .args(["list", "-signature-algorithms"])
            .output()
            .is_ok_and(|output| {
                output.status.success()
                    && String::from_utf8_lossy(&output.stdout).contains("SLH-DSA-SHA2-128s")
            });
        if !supported {
            eprintln!("skipped: no OpenSSL with SLH-DSA-SHA2-128s (3.5 or later) on PATH");
            return;
        }
        let (public, message, signature) = positive();
        // RFC 9909 SubjectPublicKeyInfo: id-slh-dsa-sha2-128s (2.16.840.1.101.3.4.3.20), no
        // parameters, and the 32-byte public key as a BIT STRING.
        let mut spki = vec![
            0x30, 0x30, 0x30, 0x0b, 0x06, 0x09, 0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x03,
            0x14, 0x03, 0x21, 0x00,
        ];
        spki.extend_from_slice(&public);
        let dir = tempfile::tempdir().unwrap();
        let key = dir.path().join("pk.der");
        let input = dir.path().join("message");
        fs::write(&key, &spki).unwrap();
        fs::write(&input, &message).unwrap();
        let verify = |signature: &[u8]| {
            let path = dir.path().join("signature");
            fs::write(&path, signature).unwrap();
            Command::new("openssl")
                .args(["pkeyutl", "-verify", "-pubin", "-keyform", "DER", "-rawin"])
                .arg("-inkey")
                .arg(&key)
                .arg("-in")
                .arg(&input)
                .arg("-sigfile")
                .arg(&path)
                .output()
                .unwrap()
                .status
                .success()
        };
        assert!(verify(&signature), "OpenSSL rejected the recorded vector");
        assert!(
            !verify(&flip_bit(&signature, 100)),
            "OpenSSL accepted a flipped bit"
        );
    }
}
