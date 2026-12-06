//! Detached offline archive root seal contract, canonical root-digest builder,
//! ASCII preimage generator, and structural/digest verifier.
//!
//! Structural inspection verifies schema, duplicate-key rejection, canonical RFC 4648 base64,
//! algorithm key/signature byte lengths, `key_id` binding, and bundle/root digests.
//! It never claims cryptographic signature verification unless a `SealVerifier` backend is supplied
//! (see `crate::seal_crypto::DefaultSealVerifier`).

use crate::json;
use crate::time_anchor::{
    AnchorOutcome, TIME_ANCHOR_CRYPTOGRAPHIC_SCOPE, TimeAnchorTrust, TimeAttestation,
    anchor_outcome,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::fmt;
use std::sync::OnceLock;

pub const SEAL_VERSION: &str = "agentciv-archive-seal/0.1-draft";
pub const PREIMAGE_VERSION: &str = "agentciv-archive-seal-v1";
pub const ROOT_DIGEST_PREFIX: &str = "agentciv-archive-root-v1";
pub const MAX_SEAL_BYTES: usize = 64 * 1024;
pub const MAX_SIGNER_NOTE_BYTES: usize = 256;
pub const MAX_TIME_ANCHOR_AUTHORITY_BYTES: usize = 256;
pub const MAX_TIME_ANCHOR_PROOF_BYTES: usize = 16 * 1024;
pub const TIME_ANCHOR_STRUCTURAL_SCOPE: &str = "structural_and_digest_binding_only";
pub const CRYPTO_NOT_ATTEMPTED: &str = "not_attempted";
pub const CRYPTO_VERIFIED: &str = "verified";
pub const CRYPTO_FAILED: &str = "failed";
pub const CRYPTO_UNSUPPORTED: &str = "unsupported_algorithm";

const SEAL_SCHEMA: &str = include_str!("../../../schemas/archive-seal.schema.json");

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SealAlgorithm {
    #[serde(rename = "ed25519")]
    Ed25519,
    #[serde(rename = "ml-dsa-65")]
    MlDsa65,
    #[serde(rename = "ed25519+ml-dsa-65")]
    Ed25519MlDsa65,
    #[serde(rename = "slh-dsa-sha2-128s")]
    SlhDsaSha2_128s,
}

impl SealAlgorithm {
    pub const ALL: [Self; 4] = [
        Self::Ed25519,
        Self::MlDsa65,
        Self::Ed25519MlDsa65,
        Self::SlhDsaSha2_128s,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Ed25519 => "ed25519",
            Self::MlDsa65 => "ml-dsa-65",
            Self::Ed25519MlDsa65 => "ed25519+ml-dsa-65",
            Self::SlhDsaSha2_128s => "slh-dsa-sha2-128s",
        }
    }

    pub const fn pubkey_len(self) -> usize {
        match self {
            Self::Ed25519 => 32,
            Self::MlDsa65 => 1952,
            Self::Ed25519MlDsa65 => 1984,
            Self::SlhDsaSha2_128s => 32,
        }
    }

    pub const fn signature_len(self) -> usize {
        match self {
            Self::Ed25519 => 64,
            Self::MlDsa65 => 3309,
            Self::Ed25519MlDsa65 => 3373,
            Self::SlhDsaSha2_128s => 7856,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum TimeAnchorKind {
    #[serde(rename = "rfc3161_tsa")]
    Rfc3161Tsa,
    #[serde(rename = "roughtime")]
    Roughtime,
    #[serde(rename = "transparency_log_inclusion")]
    TransparencyLogInclusion,
}

impl TimeAnchorKind {
    pub const ALL: [Self; 3] = [
        Self::Rfc3161Tsa,
        Self::Roughtime,
        Self::TransparencyLogInclusion,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Rfc3161Tsa => "rfc3161_tsa",
            Self::Roughtime => "roughtime",
            Self::TransparencyLogInclusion => "transparency_log_inclusion",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SealError {
    InvalidBundle(&'static str),
    SealTooLarge,
    InvalidJson,
    InvalidSealSchema,
    SignerNoteTooLarge,
    BundleDigestMismatch,
    RootDigestMismatch,
    InvalidBase64,
    InvalidPubkeyLength,
    InvalidSignatureLength,
    KeyIdMismatch,
    InvalidTimeAnchorAuthority,
    TimeAnchorProofTooLarge,
    TimeAnchorDigestMismatch,
    UnsupportedAlgorithm,
    CryptographicVerificationFailed,
    MalformedPublicKey,
    InvalidContextLength,
    TimeAnchorProofMalformed,
    TimeAnchorAuthorityMismatch,
    TimeAnchorAuthorityUntrusted,
    TimeAnchorKindUnsupported,
    TimeAnchorSignatureInvalid,
    TimeAnchorLogUnauthenticated,
    TimeAnchorInclusionInvalid,
    TimeAnchorNonceMismatch,
    TimeAnchorDelegationInvalid,
    TimeAnchorNotTimestamped,
    TimeAnchorTimeMismatch,
    PolicyTooLarge,
    InvalidPolicy,
    InvalidTrustRoot,
    InvalidEvaluationTime,
    InvalidRenewalSchema,
    RenewalPriorSealMismatch,
    RenewalChainCycle,
    RenewalChainTooLong,
    SealSetPolicyNeedsSetVerification,
    WeakAlgorithmPolicyNeedsChainVerification,
    SealSetPolicyWithoutRequiredKeys,
    SealSetMemberCount,
}

impl SealError {
    pub const fn code(self) -> &'static str {
        match self {
            Self::InvalidBundle(code) => code,
            Self::SealTooLarge => "seal_too_large",
            Self::InvalidJson => "invalid_json",
            Self::InvalidSealSchema => "invalid_seal_schema",
            Self::SignerNoteTooLarge => "signer_note_too_large",
            Self::BundleDigestMismatch => "bundle_digest_mismatch",
            Self::RootDigestMismatch => "root_digest_mismatch",
            Self::InvalidBase64 => "invalid_base64",
            Self::InvalidPubkeyLength => "invalid_pubkey_length",
            Self::InvalidSignatureLength => "invalid_signature_length",
            Self::KeyIdMismatch => "key_id_mismatch",
            Self::InvalidTimeAnchorAuthority => "invalid_time_anchor_authority",
            Self::TimeAnchorProofTooLarge => "time_anchor_proof_too_large",
            Self::TimeAnchorDigestMismatch => "time_anchor_digest_mismatch",
            Self::UnsupportedAlgorithm => "unsupported_algorithm",
            Self::CryptographicVerificationFailed => "cryptographic_verification_failed",
            Self::MalformedPublicKey => "malformed_public_key",
            Self::InvalidContextLength => "invalid_context_length",
            Self::TimeAnchorProofMalformed => "time_anchor_proof_malformed",
            Self::TimeAnchorAuthorityMismatch => "time_anchor_authority_mismatch",
            Self::TimeAnchorAuthorityUntrusted => "time_anchor_authority_untrusted",
            Self::TimeAnchorKindUnsupported => "time_anchor_kind_unsupported",
            Self::TimeAnchorSignatureInvalid => "time_anchor_signature_invalid",
            Self::TimeAnchorLogUnauthenticated => "time_anchor_log_unauthenticated",
            Self::TimeAnchorInclusionInvalid => "time_anchor_inclusion_invalid",
            Self::TimeAnchorNonceMismatch => "time_anchor_nonce_mismatch",
            Self::TimeAnchorDelegationInvalid => "time_anchor_delegation_invalid",
            Self::TimeAnchorNotTimestamped => "time_anchor_not_timestamped",
            Self::TimeAnchorTimeMismatch => "time_anchor_time_mismatch",
            Self::PolicyTooLarge => "policy_too_large",
            Self::InvalidPolicy => "invalid_policy",
            Self::InvalidTrustRoot => "invalid_trust_root",
            Self::InvalidEvaluationTime => "invalid_evaluation_time",
            Self::InvalidRenewalSchema => "invalid_renewal_schema",
            Self::RenewalPriorSealMismatch => "renewal_prior_seal_mismatch",
            Self::RenewalChainCycle => "renewal_chain_cycle",
            Self::RenewalChainTooLong => "renewal_chain_too_long",
            Self::SealSetPolicyNeedsSetVerification => "seal_set_policy_requires_verify_seal_set",
            Self::WeakAlgorithmPolicyNeedsChainVerification => {
                "weak_algorithm_policy_requires_verify_seal_chain"
            }
            Self::SealSetPolicyWithoutRequiredKeys => "seal_set_policy_without_required_keys",
            Self::SealSetMemberCount => "seal_set_member_count",
        }
    }
}

impl fmt::Display for SealError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.code())
    }
}

impl std::error::Error for SealError {}

/// Pluggable cryptographic signature verifier for offline archive root seals.
///
/// Implementations verify `signature` over the exact ASCII `preimage` bytes using `pubkey`
/// under `alg`. Returning `Ok(())` attests only to cryptographic key binding for the preimage;
/// it does not grant authority, trust, or copying permission.
pub trait SealVerifier {
    fn verify(
        &self,
        alg: SealAlgorithm,
        pubkey: &[u8],
        preimage: &[u8],
        signature: &[u8],
    ) -> std::result::Result<(), SealError>;
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RootDigestSummary {
    pub bundle_sha256: String,
    pub canonical_records_sha256: String,
    pub record_count: usize,
    pub root_digest_sha256: String,
    pub preimage_version: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TimeAnchor {
    pub kind: TimeAnchorKind,
    pub anchored_digest_sha256: String,
    pub observed_at: String,
    pub authority: String,
    pub proof_base64: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TimeAnchorSummary {
    pub kind: TimeAnchorKind,
    pub anchored_digest_sha256: String,
    pub observed_at: String,
    pub authority: String,
    pub proof_bytes: usize,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ArchiveSeal {
    pub seal_version: String,
    pub bundle_sha256: String,
    pub root_digest_sha256: String,
    pub preimage_version: String,
    pub alg: SealAlgorithm,
    pub key_id: String,
    pub pubkey_b64: String,
    pub signature_b64: String,
    pub sealed_at: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub signer_note: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub time_anchor: Option<TimeAnchor>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SealInspectionReport {
    pub valid: bool,
    pub seal_version: String,
    pub preimage_version: String,
    pub alg: SealAlgorithm,
    pub key_id: String,
    pub sealed_at: String,
    pub bundle_sha256: String,
    pub canonical_records_sha256: String,
    pub record_count: usize,
    pub root_digest_sha256: String,
    pub verification_scope: String,
    pub structural_checks_passed: bool,
    pub cryptographic_verification: String,
    pub cryptographic_verification_error: Option<String>,
    pub cryptographic_signature_verified: bool,
    pub pq_seal_feature_enabled: bool,
    pub time_anchor_present: bool,
    pub time_anchor_verification_scope: Option<String>,
    /// `not_present`, `not_attempted` (no trust roots supplied), `verified`, `failed`,
    /// `authority_untrusted`, or `kind_unsupported`.
    pub time_anchor_verification: String,
    pub time_anchor_verification_error: Option<String>,
    pub time_anchor_cryptographically_verified: bool,
    /// Signed statements that the anchored preimage digest existed no later than a time.
    pub time_anchor_attestations: Vec<TimeAttestation>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub time_anchor: Option<TimeAnchorSummary>,
    pub source_authenticity: String,
    pub authority_transferred: bool,
}

fn seal_validator() -> &'static jsonschema::Validator {
    static VALIDATOR: OnceLock<jsonschema::Validator> = OnceLock::new();
    VALIDATOR.get_or_init(|| {
        let schema: Value = serde_json::from_str(SEAL_SCHEMA).expect("bundled seal schema parses");
        jsonschema::options()
            .should_validate_formats(true)
            .build(&schema)
            .expect("bundled seal schema compiles")
    })
}

fn hex_lower(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn sha256_hex(bytes: &[u8]) -> String {
    hex_lower(&Sha256::digest(bytes))
}

const B64_ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// Encode raw bytes into canonical RFC 4648 standard base64 with `=` padding.
pub fn encode_base64(input: &[u8]) -> String {
    let mut output = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = u32::from(chunk[0]);
        let b1 = if chunk.len() > 1 {
            u32::from(chunk[1])
        } else {
            0
        };
        let b2 = if chunk.len() > 2 {
            u32::from(chunk[2])
        } else {
            0
        };
        let triple = (b0 << 16) | (b1 << 8) | b2;
        output.push(B64_ALPHABET[((triple >> 18) & 0x3f) as usize] as char);
        output.push(B64_ALPHABET[((triple >> 12) & 0x3f) as usize] as char);
        if chunk.len() > 1 {
            output.push(B64_ALPHABET[((triple >> 6) & 0x3f) as usize] as char);
        } else {
            output.push('=');
        }
        if chunk.len() > 2 {
            output.push(B64_ALPHABET[(triple & 0x3f) as usize] as char);
        } else {
            output.push('=');
        }
    }
    output
}

fn decode_b64_char(byte: u8) -> std::result::Result<u8, SealError> {
    match byte {
        b'A'..=b'Z' => Ok(byte - b'A'),
        b'a'..=b'z' => Ok(byte - b'a' + 26),
        b'0'..=b'9' => Ok(byte - b'0' + 52),
        b'+' => Ok(62),
        b'/' => Ok(63),
        _ => Err(SealError::InvalidBase64),
    }
}

/// Strictly decode canonical RFC 4648 standard base64 (with mandatory `=` padding,
/// zero non-canonical trailing bits, and no whitespace or URL-safe characters).
pub fn decode_base64_canonical(input: &str) -> std::result::Result<Vec<u8>, SealError> {
    let bytes = input.as_bytes();
    if bytes.is_empty() || !bytes.len().is_multiple_of(4) {
        return Err(SealError::InvalidBase64);
    }
    let mut output = Vec::with_capacity((bytes.len() / 4) * 3);
    let chunk_count = bytes.len() / 4;
    for (index, chunk) in bytes.as_chunks::<4>().0.iter().enumerate() {
        let is_last = index + 1 == chunk_count;
        let v0 = decode_b64_char(chunk[0])?;
        let v1 = decode_b64_char(chunk[1])?;
        match (chunk[2], chunk[3]) {
            (b'=', b'=') => {
                if !is_last || (v1 & 0x0f) != 0 {
                    return Err(SealError::InvalidBase64);
                }
                output.push((v0 << 2) | (v1 >> 4));
            }
            (c2, b'=') => {
                if !is_last {
                    return Err(SealError::InvalidBase64);
                }
                let v2 = decode_b64_char(c2)?;
                if (v2 & 0x03) != 0 {
                    return Err(SealError::InvalidBase64);
                }
                output.push((v0 << 2) | (v1 >> 4));
                output.push((v1 << 4) | (v2 >> 2));
            }
            (b'=', _) => return Err(SealError::InvalidBase64),
            (c2, c3) => {
                let v2 = decode_b64_char(c2)?;
                let v3 = decode_b64_char(c3)?;
                output.push((v0 << 2) | (v1 >> 4));
                output.push((v1 << 4) | (v2 >> 2));
                output.push((v2 << 6) | v3);
            }
        }
    }
    if encode_base64(&output) != input {
        return Err(SealError::InvalidBase64);
    }
    Ok(output)
}

/// Compute `key_id = hex(SHA-256(alg || ":" || pubkey_bytes))`.
///
/// For composite `ed25519+ml-dsa-65`, `pubkey_bytes` is the RFC 10073
/// `id-MLDSA65-Ed25519-SHA512` serialization: the 1952-byte ML-DSA-65 public key followed by
/// the 32-byte Ed25519 public key.
pub fn compute_key_id(alg: SealAlgorithm, pubkey_bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(alg.as_str().as_bytes());
    hasher.update(b":");
    hasher.update(pubkey_bytes);
    hex_lower(&hasher.finalize())
}

/// Validate an archive bundle and compute its deterministic canonical root digest summary.
pub fn compute_root_digest(
    bundle_input: &str,
) -> std::result::Result<RootDigestSummary, SealError> {
    let bundle = crate::validate(bundle_input).map_err(SealError::InvalidBundle)?;
    let bundle_sha256 = sha256_hex(bundle_input.as_bytes());

    let mut pairs: Vec<(&str, &str)> = bundle
        .entries
        .iter()
        .map(|entry| (entry.event_id.as_str(), entry.sha256.as_str()))
        .collect();
    pairs.sort_unstable();

    let mut records_hasher = Sha256::new();
    for (event_id, record_sha256) in &pairs {
        records_hasher.update(event_id.len().to_string().as_bytes());
        records_hasher.update(b":");
        records_hasher.update(event_id.as_bytes());
        records_hasher.update(b":");
        records_hasher.update(record_sha256.as_bytes());
        records_hasher.update(b"\n");
    }
    let canonical_records_sha256 = hex_lower(&records_hasher.finalize());

    let record_count = bundle.entries.len();
    let root_preimage = format!(
        "{ROOT_DIGEST_PREFIX}\n{bundle_sha256}\n{canonical_records_sha256}\n{record_count}\n"
    );
    let root_digest_sha256 = sha256_hex(root_preimage.as_bytes());

    Ok(RootDigestSummary {
        bundle_sha256,
        canonical_records_sha256,
        record_count,
        root_digest_sha256,
        preimage_version: PREIMAGE_VERSION.to_owned(),
    })
}

/// Build the fixed-order ASCII seal preimage signed by a detached archive root seal.
///
/// Format:
/// `agentciv-archive-seal-v1\n<bundle_sha256>\n<root_digest_sha256>\n<alg>\n<key_id>\n<sealed_at>\n`
///
/// Callers must pass validated single-line fields (no embedded CR or LF), as enforced by
/// `inspect_seal_envelope` and `verify_seal_envelope`.
pub fn build_seal_preimage(
    bundle_sha256: &str,
    root_digest_sha256: &str,
    alg: SealAlgorithm,
    key_id: &str,
    sealed_at: &str,
) -> String {
    format!(
        "{PREIMAGE_VERSION}\n{bundle_sha256}\n{root_digest_sha256}\n{}\n{key_id}\n{sealed_at}\n",
        alg.as_str()
    )
}

/// Compute the lowercase hex SHA-256 of the exact ASCII seal preimage.
///
/// An optional `time_anchor.anchored_digest_sha256` must equal this value, binding the
/// external timestamp receipt or inclusion proof to both the archive bundle bytes/root digest
/// and the seal's signing key, algorithm, and declared `sealed_at` metadata.
pub fn compute_seal_preimage_sha256(preimage: &str) -> String {
    sha256_hex(preimage.as_bytes())
}

pub(crate) struct VerifiedEnvelope {
    pub seal: ArchiveSeal,
    pub summary: RootDigestSummary,
    pub pubkey: Vec<u8>,
    pub signature: Vec<u8>,
    pub preimage: String,
    pub time_anchor: Option<TimeAnchorSummary>,
}

pub(crate) fn validate_time_anchor(
    anchor: &TimeAnchor,
    expected_preimage_sha256: &str,
) -> std::result::Result<TimeAnchorSummary, SealError> {
    if anchor.authority.trim().is_empty()
        || anchor.authority.len() > MAX_TIME_ANCHOR_AUTHORITY_BYTES
        || anchor.authority.bytes().any(|byte| byte.is_ascii_control())
    {
        return Err(SealError::InvalidTimeAnchorAuthority);
    }
    if anchor.anchored_digest_sha256 != expected_preimage_sha256 {
        return Err(SealError::TimeAnchorDigestMismatch);
    }
    let proof = decode_base64_canonical(&anchor.proof_base64)?;
    if proof.len() > MAX_TIME_ANCHOR_PROOF_BYTES {
        return Err(SealError::TimeAnchorProofTooLarge);
    }
    Ok(TimeAnchorSummary {
        kind: anchor.kind,
        anchored_digest_sha256: anchor.anchored_digest_sha256.clone(),
        observed_at: anchor.observed_at.clone(),
        authority: anchor.authority.clone(),
        proof_bytes: proof.len(),
    })
}

/// Signed fields shared by seals and renewal seals.
pub(crate) struct SignedFields<'a> {
    pub bundle_sha256: &'a str,
    pub root_digest_sha256: &'a str,
    pub alg: SealAlgorithm,
    pub key_id: &'a str,
    pub pubkey_b64: &'a str,
    pub signature_b64: &'a str,
    pub signer_note: Option<&'a str>,
}

/// Check digests, signer note bounds, canonical base64, key and signature lengths, and
/// `key_id` binding. Returns the decoded public key and signature bytes.
pub(crate) fn check_signed_fields(
    summary: &RootDigestSummary,
    fields: &SignedFields<'_>,
) -> std::result::Result<(Vec<u8>, Vec<u8>), SealError> {
    if fields
        .signer_note
        .is_some_and(|note| note.len() > MAX_SIGNER_NOTE_BYTES)
    {
        return Err(SealError::SignerNoteTooLarge);
    }
    if fields.bundle_sha256 != summary.bundle_sha256 {
        return Err(SealError::BundleDigestMismatch);
    }
    if fields.root_digest_sha256 != summary.root_digest_sha256 {
        return Err(SealError::RootDigestMismatch);
    }
    let pubkey = decode_base64_canonical(fields.pubkey_b64)?;
    if pubkey.len() != fields.alg.pubkey_len() {
        return Err(SealError::InvalidPubkeyLength);
    }
    let signature = decode_base64_canonical(fields.signature_b64)?;
    if signature.len() != fields.alg.signature_len() {
        return Err(SealError::InvalidSignatureLength);
    }
    if fields.key_id != compute_key_id(fields.alg, &pubkey) {
        return Err(SealError::KeyIdMismatch);
    }
    Ok((pubkey, signature))
}

/// Parse a seal document (size bound, duplicate keys, schema) without checking a bundle.
pub(crate) fn parse_seal_document(seal_input: &str) -> std::result::Result<ArchiveSeal, SealError> {
    if seal_input.len() > MAX_SEAL_BYTES {
        return Err(SealError::SealTooLarge);
    }
    let value = json::parse(seal_input).map_err(|_| SealError::InvalidJson)?;
    if !seal_validator().is_valid(&value) {
        return Err(SealError::InvalidSealSchema);
    }
    serde_json::from_value(value).map_err(|_| SealError::InvalidSealSchema)
}

/// Check a seal document against an already computed bundle summary.
pub(crate) fn check_seal_against(
    summary: RootDigestSummary,
    seal_input: &str,
) -> std::result::Result<VerifiedEnvelope, SealError> {
    let seal = parse_seal_document(seal_input)?;
    let (pubkey, signature) = check_signed_fields(
        &summary,
        &SignedFields {
            bundle_sha256: &seal.bundle_sha256,
            root_digest_sha256: &seal.root_digest_sha256,
            alg: seal.alg,
            key_id: &seal.key_id,
            pubkey_b64: &seal.pubkey_b64,
            signature_b64: &seal.signature_b64,
            signer_note: seal.signer_note.as_deref(),
        },
    )?;
    let preimage = build_seal_preimage(
        &seal.bundle_sha256,
        &seal.root_digest_sha256,
        seal.alg,
        &seal.key_id,
        &seal.sealed_at,
    );
    let expected_preimage_sha256 = compute_seal_preimage_sha256(&preimage);
    let time_anchor = match &seal.time_anchor {
        Some(anchor) => Some(validate_time_anchor(anchor, &expected_preimage_sha256)?),
        None => None,
    };
    Ok(VerifiedEnvelope {
        seal,
        summary,
        pubkey,
        signature,
        preimage,
        time_anchor,
    })
}

fn check_envelope(
    bundle_input: &str,
    seal_input: &str,
) -> std::result::Result<VerifiedEnvelope, SealError> {
    if seal_input.len() > MAX_SEAL_BYTES {
        return Err(SealError::SealTooLarge);
    }
    check_seal_against(compute_root_digest(bundle_input)?, seal_input)
}

fn build_report(
    checked: VerifiedEnvelope,
    crypto: Option<std::result::Result<(), SealError>>,
    anchor: AnchorOutcome,
) -> SealInspectionReport {
    let time_anchor_present = checked.time_anchor.is_some();
    let anchor_verified = anchor.is_verified();
    let time_anchor_verification_scope = time_anchor_present.then(|| {
        if anchor_verified {
            TIME_ANCHOR_CRYPTOGRAPHIC_SCOPE
        } else {
            TIME_ANCHOR_STRUCTURAL_SCOPE
        }
        .to_owned()
    });
    let (status, error) = match crypto {
        None => (CRYPTO_NOT_ATTEMPTED, None),
        Some(Ok(())) => (CRYPTO_VERIFIED, None),
        Some(Err(SealError::UnsupportedAlgorithm)) => (
            CRYPTO_UNSUPPORTED,
            Some(SealError::UnsupportedAlgorithm.code().to_owned()),
        ),
        Some(Err(other)) => (CRYPTO_FAILED, Some(other.code().to_owned())),
    };
    let verified = status == CRYPTO_VERIFIED;
    SealInspectionReport {
        valid: true,
        seal_version: checked.seal.seal_version,
        preimage_version: checked.seal.preimage_version,
        alg: checked.seal.alg,
        key_id: checked.seal.key_id,
        sealed_at: checked.seal.sealed_at,
        bundle_sha256: checked.summary.bundle_sha256,
        canonical_records_sha256: checked.summary.canonical_records_sha256,
        record_count: checked.summary.record_count,
        root_digest_sha256: checked.summary.root_digest_sha256,
        verification_scope: if verified {
            "structural_digest_and_signature"
        } else {
            "structural_and_digest_only"
        }
        .to_owned(),
        structural_checks_passed: true,
        cryptographic_verification: status.to_owned(),
        cryptographic_verification_error: error,
        cryptographic_signature_verified: verified,
        pq_seal_feature_enabled: crate::seal_crypto::PQ_SEAL_ENABLED,
        time_anchor_present,
        time_anchor_verification_scope,
        time_anchor_verification: anchor.status.to_owned(),
        time_anchor_verification_error: anchor.error.map(|error| error.code().to_owned()),
        time_anchor_cryptographically_verified: anchor_verified,
        time_anchor_attestations: anchor.attestations,
        time_anchor: checked.time_anchor,
        source_authenticity: if verified {
            "key_possession_verified_only"
        } else {
            "unverified"
        }
        .to_owned(),
        authority_transferred: false,
    }
}

/// Perform structural, schema, digest, key-length, `key_id` binding, and optional time-anchor
/// structural/digest-binding checks on a detached seal.
///
/// This function does NOT verify the cryptographic signature or cryptographic time-anchor proof
/// and explicitly reports `verification_scope = "structural_and_digest_only"`,
/// `cryptographic_verification = "not_attempted"`, `cryptographic_signature_verified = false`,
/// and `time_anchor_cryptographically_verified = false`.
pub fn inspect_seal_envelope(
    bundle_input: &str,
    seal_input: &str,
) -> std::result::Result<SealInspectionReport, SealError> {
    let checked = check_envelope(bundle_input, seal_input)?;
    let anchor = anchor_outcome(checked.seal.time_anchor.as_ref(), None);
    Ok(build_report(checked, None, anchor))
}

/// Perform structural checks (which must pass) and then attempt cryptographic signature
/// verification with `verifier`, reporting the cryptographic outcome separately.
///
/// Structural failures return `Err`. A cryptographic failure or unsupported algorithm returns
/// `Ok` with `cryptographic_verification` set to `"failed"` or `"unsupported_algorithm"`,
/// `cryptographic_signature_verified = false`, and the specific error code in
/// `cryptographic_verification_error`.
pub fn inspect_seal_with_verifier<V: SealVerifier + ?Sized>(
    bundle_input: &str,
    seal_input: &str,
    verifier: &V,
) -> std::result::Result<SealInspectionReport, SealError> {
    inspect_seal_with_trust(bundle_input, seal_input, verifier, None)
}

/// Like [`inspect_seal_with_verifier`], and when `trust` is supplied also verifies a present
/// `time_anchor` cryptographically, reporting the anchor outcome in its own fields. Neither a
/// failed signature nor a failed anchor turns into an `Err` here.
pub fn inspect_seal_with_trust<V: SealVerifier + ?Sized>(
    bundle_input: &str,
    seal_input: &str,
    verifier: &V,
    trust: Option<&TimeAnchorTrust>,
) -> std::result::Result<SealInspectionReport, SealError> {
    let checked = check_envelope(bundle_input, seal_input)?;
    let outcome = verifier.verify(
        checked.seal.alg,
        &checked.pubkey,
        checked.preimage.as_bytes(),
        &checked.signature,
    );
    let anchor = anchor_outcome(checked.seal.time_anchor.as_ref(), trust);
    Ok(build_report(checked, Some(outcome), anchor))
}

/// Perform structural/digest checks AND cryptographic signature verification via `verifier`.
///
/// A passing cryptographic check proves only that the signature matches the supplied public key
/// over the canonical preimage; it does not establish real-world identity, truth, time, or
/// authority. If a `time_anchor` is present, its structure and digest binding are checked, while
/// `time_anchor_cryptographically_verified` remains `false` (no trust roots are supplied here;
/// see [`verify_seal_envelope_with_trust`]).
pub fn verify_seal_envelope<V: SealVerifier + ?Sized>(
    bundle_input: &str,
    seal_input: &str,
    verifier: &V,
) -> std::result::Result<SealInspectionReport, SealError> {
    verify_seal_envelope_with_trust(bundle_input, seal_input, verifier, None)
}

/// Like [`verify_seal_envelope`], and when `trust` is supplied also verifies a present
/// `time_anchor`. An anchor whose authority is trusted but whose proof fails returns that
/// `time_anchor_*` error. An anchor from an untrusted authority, or of kind `rfc3161_tsa`,
/// is reported (`authority_untrusted` or `kind_unsupported`) and is not an error.
pub fn verify_seal_envelope_with_trust<V: SealVerifier + ?Sized>(
    bundle_input: &str,
    seal_input: &str,
    verifier: &V,
    trust: Option<&TimeAnchorTrust>,
) -> std::result::Result<SealInspectionReport, SealError> {
    let checked = check_envelope(bundle_input, seal_input)?;
    verifier.verify(
        checked.seal.alg,
        &checked.pubkey,
        checked.preimage.as_bytes(),
        &checked.signature,
    )?;
    let anchor = anchor_outcome(checked.seal.time_anchor.as_ref(), trust);
    if let Some(error) = anchor.failure() {
        return Err(error);
    }
    Ok(build_report(checked, Some(Ok(())), anchor))
}
