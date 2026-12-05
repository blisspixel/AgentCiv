//! Detached file seals (`agentciv-file-seal/0.1-draft`): a signature over one file's SHA-256
//! digest, byte length, declared name, and declared purpose.
//!
//! A file seal is a sibling of the archive root seal, not a variant of it. Its preimage starts
//! with its own version line (`agentciv-file-seal-v1`), so a signature made for a file seal can
//! never be read as an archive seal or a renewal, and the reverse. The `purpose` line separates
//! uses of file seals from each other (a release manifest seal is not a key statement seal).
//!
//! It reuses the seal algorithms, the key file, `key_id`, and canonical base64 of the archive
//! seal. It has no time anchor in this draft: `sealed_at` is the signer's own claim.
//!
//! A verified file seal shows only that the holder of the named key signed these exact bytes
//! under this name and purpose. It does not show who holds the key, how the file was built,
//! that its contents are true, or when it was signed.

use crate::issue::{IssueError, MlDsaRandomness, SealKey, canonical_utc};
use crate::json;
use crate::seal::{
    MAX_SEAL_BYTES, MAX_SIGNER_NOTE_BYTES, SealAlgorithm, SealError, SealVerifier, compute_key_id,
    decode_base64_canonical, encode_base64,
};
use crate::seal_crypto::{DefaultSealVerifier, PQ_SEAL_ENABLED};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::fmt;
use std::sync::OnceLock;

pub const FILE_SEAL_VERSION: &str = "agentciv-file-seal/0.1-draft";
pub const FILE_SEAL_PREIMAGE_VERSION: &str = "agentciv-file-seal-v1";
/// Largest file a file seal may cover.
pub const MAX_SUBJECT_BYTES: usize = 16 * 1024 * 1024;
/// Longest declared subject name.
pub const MAX_SUBJECT_NAME_BYTES: usize = 128;

const FILE_SEAL_SCHEMA: &str = include_str!("../../../schemas/file-seal.schema.json");

/// What the sealed file is declared to be. A closed list: a verifier names the purpose it
/// expects and refuses any other.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum FileSealPurpose {
    /// The `SHA256SUMS` manifest of a native release.
    #[serde(rename = "agentciv-release-manifest")]
    ReleaseManifest,
    /// A release key statement (a key addition or a revocation) under `release/keys`.
    #[serde(rename = "agentciv-release-key-statement")]
    ReleaseKeyStatement,
}

impl FileSealPurpose {
    pub const ALL: [Self; 2] = [Self::ReleaseManifest, Self::ReleaseKeyStatement];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::ReleaseManifest => "agentciv-release-manifest",
            Self::ReleaseKeyStatement => "agentciv-release-key-statement",
        }
    }

    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|purpose| purpose.as_str() == name)
    }
}

/// A file seal failure. Codes are stable snake_case strings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileSealError {
    SubjectTooLarge,
    InvalidSubjectName,
    UnknownPurpose,
    InvalidFileSealSchema,
    PurposeMismatch,
    SubjectNameMismatch,
    SubjectLengthMismatch,
    SubjectDigestMismatch,
    InvalidSealedAt,
    /// No trusted key id was supplied; a file seal is never accepted on its own word.
    NoTrustedKey,
    /// The seal verifies but its key is not one the verifier pinned.
    KeyNotTrusted,
    /// The seal's claimed time is earlier than the key's `not_before`.
    SealedBeforeKeyNotBefore,
    InvalidReleaseKeySet,
    /// The release key set lists no active key, so nothing can satisfy it.
    NoActiveReleaseKey,
    SealSetMemberCount,
    /// The verifier's key set copy parsed, but a statement or seal it names did not verify.
    ReleaseKeySetUnverified,
    /// The newer key set does not extend the verifier's earlier copy under the succession rule.
    ReleaseKeySetNotASuccessor,
    /// A stated trusted time, refresh time, or decision time is not canonical, or the trusted
    /// time is later than the decision time.
    InvalidTrustTime,
    /// A shared seal check failed with this code (JSON, base64, lengths, `key_id`, signature).
    Seal(SealError),
    /// Issuing failed with this code.
    Issue(IssueError),
}

impl FileSealError {
    pub const fn code(self) -> &'static str {
        match self {
            Self::SubjectTooLarge => "subject_too_large",
            Self::InvalidSubjectName => "invalid_subject_name",
            Self::UnknownPurpose => "unknown_purpose",
            Self::InvalidFileSealSchema => "invalid_file_seal_schema",
            Self::PurposeMismatch => "purpose_mismatch",
            Self::SubjectNameMismatch => "subject_name_mismatch",
            Self::SubjectLengthMismatch => "subject_length_mismatch",
            Self::SubjectDigestMismatch => "subject_digest_mismatch",
            Self::InvalidSealedAt => "invalid_sealed_at",
            Self::NoTrustedKey => "no_trusted_key",
            Self::KeyNotTrusted => "key_not_trusted",
            Self::SealedBeforeKeyNotBefore => "sealed_before_key_not_before",
            Self::InvalidReleaseKeySet => "invalid_release_key_set",
            Self::NoActiveReleaseKey => "release_key_set_has_no_active_key",
            Self::SealSetMemberCount => "seal_set_member_count",
            Self::ReleaseKeySetUnverified => "release_key_set_unverified",
            Self::ReleaseKeySetNotASuccessor => "release_key_set_not_a_successor",
            Self::InvalidTrustTime => "invalid_trust_time",
            Self::Seal(error) => error.code(),
            Self::Issue(error) => error.code(),
        }
    }
}

impl fmt::Display for FileSealError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.code())
    }
}

impl std::error::Error for FileSealError {}

/// The file seal document.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FileSeal {
    pub file_seal_version: String,
    pub preimage_version: String,
    pub purpose: FileSealPurpose,
    pub subject_name: String,
    pub subject_bytes: u64,
    pub subject_sha256: String,
    pub alg: SealAlgorithm,
    pub key_id: String,
    pub pubkey_b64: String,
    pub signature_b64: String,
    pub sealed_at: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub signer_note: Option<String>,
}

fn validator() -> &'static jsonschema::Validator {
    static VALIDATOR: OnceLock<jsonschema::Validator> = OnceLock::new();
    VALIDATOR.get_or_init(|| {
        let schema: Value =
            serde_json::from_str(FILE_SEAL_SCHEMA).expect("bundled file seal schema parses");
        jsonschema::options()
            .should_validate_formats(true)
            .build(&schema)
            .expect("bundled file seal schema compiles")
    })
}

pub(crate) fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// Whether `name` is a permitted subject name: 1 to 128 of `A-Z a-z 0-9 _ . -`, not starting
/// with a dot or hyphen.
pub fn valid_subject_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= MAX_SUBJECT_NAME_BYTES
        && !name.starts_with(['.', '-'])
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'.' | b'-'))
}

/// Build the fixed-order ASCII preimage a file seal signs:
///
/// `agentciv-file-seal-v1\n<purpose>\n<subject_name>\n<subject_bytes>\n<subject_sha256>\n<alg>\n<key_id>\n<sealed_at>\n`
///
/// `subject_bytes` is the decimal byte length without leading zeros. Callers pass validated
/// single-line fields.
pub fn build_file_seal_preimage(
    purpose: FileSealPurpose,
    subject_name: &str,
    subject_bytes: u64,
    subject_sha256: &str,
    alg: SealAlgorithm,
    key_id: &str,
    sealed_at: &str,
) -> String {
    format!(
        "{FILE_SEAL_PREIMAGE_VERSION}\n{}\n{subject_name}\n{subject_bytes}\n{subject_sha256}\n{}\n{key_id}\n{sealed_at}\n",
        purpose.as_str(),
        alg.as_str()
    )
}

/// Parse a file seal document: size bound, duplicate members, schema.
pub fn parse_file_seal(seal_input: &str) -> Result<FileSeal, FileSealError> {
    if seal_input.len() > MAX_SEAL_BYTES {
        return Err(FileSealError::Seal(SealError::SealTooLarge));
    }
    let value = json::parse(seal_input).map_err(|_| FileSealError::Seal(SealError::InvalidJson))?;
    if !validator().is_valid(&value) {
        return Err(FileSealError::InvalidFileSealSchema);
    }
    serde_json::from_value(value).map_err(|_| FileSealError::InvalidFileSealSchema)
}

/// What the verifier expects a file seal to say. Supplied locally, never read from the seal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FileSealExpectation<'a> {
    pub purpose: FileSealPurpose,
    pub subject_name: &'a str,
}

/// The report for one verified file seal.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileSealReport {
    pub verified: bool,
    pub file_seal_version: String,
    pub preimage_version: String,
    pub purpose: FileSealPurpose,
    pub subject_name: String,
    pub subject_bytes: u64,
    pub subject_sha256: String,
    pub alg: SealAlgorithm,
    pub key_id: String,
    pub key_trusted: bool,
    pub sealed_at: String,
    pub sealed_at_basis: String,
    pub preimage_sha256: String,
    pub file_sha256: String,
    pub verification_scope: String,
    pub pq_seal_feature_enabled: bool,
    pub source_authenticity: String,
    pub build_provenance: String,
    pub authority_transferred: bool,
}

/// Check everything about a file seal over `subject` except whether its key is trusted:
/// schema, expected purpose and name, length, digest, canonical base64, key and signature
/// lengths, `key_id` binding, canonical `sealed_at`, and the signature.
pub fn check_file_seal<V: SealVerifier + ?Sized>(
    subject: &[u8],
    seal_input: &str,
    expectation: &FileSealExpectation<'_>,
    verifier: &V,
) -> Result<FileSealReport, FileSealError> {
    if subject.len() > MAX_SUBJECT_BYTES {
        return Err(FileSealError::SubjectTooLarge);
    }
    let seal = parse_file_seal(seal_input)?;
    if seal
        .signer_note
        .as_deref()
        .is_some_and(|note| note.len() > MAX_SIGNER_NOTE_BYTES)
    {
        return Err(FileSealError::Seal(SealError::SignerNoteTooLarge));
    }
    if seal.purpose != expectation.purpose {
        return Err(FileSealError::PurposeMismatch);
    }
    if seal.subject_name != expectation.subject_name {
        return Err(FileSealError::SubjectNameMismatch);
    }
    if seal.subject_bytes != subject.len() as u64 {
        return Err(FileSealError::SubjectLengthMismatch);
    }
    if seal.subject_sha256 != sha256_hex(subject) {
        return Err(FileSealError::SubjectDigestMismatch);
    }
    let pubkey = decode_base64_canonical(&seal.pubkey_b64).map_err(FileSealError::Seal)?;
    if pubkey.len() != seal.alg.pubkey_len() {
        return Err(FileSealError::Seal(SealError::InvalidPubkeyLength));
    }
    let signature = decode_base64_canonical(&seal.signature_b64).map_err(FileSealError::Seal)?;
    if signature.len() != seal.alg.signature_len() {
        return Err(FileSealError::Seal(SealError::InvalidSignatureLength));
    }
    if seal.key_id != compute_key_id(seal.alg, &pubkey) {
        return Err(FileSealError::Seal(SealError::KeyIdMismatch));
    }
    if canonical_utc(&seal.sealed_at).is_none() {
        return Err(FileSealError::InvalidSealedAt);
    }
    let preimage = build_file_seal_preimage(
        seal.purpose,
        &seal.subject_name,
        seal.subject_bytes,
        &seal.subject_sha256,
        seal.alg,
        &seal.key_id,
        &seal.sealed_at,
    );
    verifier
        .verify(seal.alg, &pubkey, preimage.as_bytes(), &signature)
        .map_err(FileSealError::Seal)?;
    Ok(FileSealReport {
        verified: true,
        file_seal_version: seal.file_seal_version,
        preimage_version: seal.preimage_version,
        purpose: seal.purpose,
        subject_name: seal.subject_name,
        subject_bytes: seal.subject_bytes,
        subject_sha256: seal.subject_sha256,
        alg: seal.alg,
        key_id: seal.key_id,
        key_trusted: false,
        sealed_at: seal.sealed_at,
        sealed_at_basis: crate::issue::SEALED_AT_BASIS.to_owned(),
        preimage_sha256: sha256_hex(preimage.as_bytes()),
        file_sha256: sha256_hex(seal_input.as_bytes()),
        verification_scope: "file_digest_length_name_purpose_and_signature".to_owned(),
        pq_seal_feature_enabled: PQ_SEAL_ENABLED,
        source_authenticity: "key_possession_verified_only".to_owned(),
        build_provenance: "not_established_by_a_file_seal".to_owned(),
        authority_transferred: false,
    })
}

/// Verify a file seal over `subject` and require its key to be one of `trusted_key_ids`
/// (lowercase hex `key_id` values the verifier pinned). An empty list is refused.
pub fn verify_file_seal<V: SealVerifier + ?Sized>(
    subject: &[u8],
    seal_input: &str,
    expectation: &FileSealExpectation<'_>,
    trusted_key_ids: &[&str],
    verifier: &V,
) -> Result<FileSealReport, FileSealError> {
    if trusted_key_ids.is_empty() {
        return Err(FileSealError::NoTrustedKey);
    }
    let mut report = check_file_seal(subject, seal_input, expectation, verifier)?;
    if !trusted_key_ids.contains(&report.key_id.as_str()) {
        return Err(FileSealError::KeyNotTrusted);
    }
    report.key_trusted = true;
    Ok(report)
}

/// Inputs for issuing a file seal.
#[derive(Clone, Copy, Debug)]
pub struct FileSealOptions<'a> {
    pub purpose: FileSealPurpose,
    pub subject_name: &'a str,
    /// The signer's claimed time, `YYYY-MM-DDTHH:MM:SSZ`.
    pub sealed_at: &'a str,
    /// Untrusted display text, at most 256 UTF-8 bytes. Not signed.
    pub signer_note: Option<&'a str>,
    /// Leave as `Hedged` for real seals.
    pub randomness: MlDsaRandomness,
}

/// An issued file seal. `file` holds the exact bytes to write.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IssuedFileSeal {
    pub file: String,
    pub report: FileSealReport,
}

/// Sign a file seal over `subject`, then verify the result with `DefaultSealVerifier` (pinned
/// to the signing key) before returning it.
pub fn issue_file_seal(
    subject: &[u8],
    key: &SealKey,
    options: &FileSealOptions<'_>,
) -> Result<IssuedFileSeal, FileSealError> {
    if subject.len() > MAX_SUBJECT_BYTES {
        return Err(FileSealError::SubjectTooLarge);
    }
    if !valid_subject_name(options.subject_name) {
        return Err(FileSealError::InvalidSubjectName);
    }
    if canonical_utc(options.sealed_at).is_none() {
        return Err(FileSealError::InvalidSealedAt);
    }
    if options
        .signer_note
        .is_some_and(|note| note.len() > MAX_SIGNER_NOTE_BYTES)
    {
        return Err(FileSealError::Issue(IssueError::SignerNoteTooLarge));
    }
    let subject_sha256 = sha256_hex(subject);
    let preimage = build_file_seal_preimage(
        options.purpose,
        options.subject_name,
        subject.len() as u64,
        &subject_sha256,
        key.alg(),
        key.key_id(),
        options.sealed_at,
    );
    let signature = key
        .sign(preimage.as_bytes(), options.randomness)
        .map_err(FileSealError::Issue)?;
    let seal = FileSeal {
        file_seal_version: FILE_SEAL_VERSION.to_owned(),
        preimage_version: FILE_SEAL_PREIMAGE_VERSION.to_owned(),
        purpose: options.purpose,
        subject_name: options.subject_name.to_owned(),
        subject_bytes: subject.len() as u64,
        subject_sha256,
        alg: key.alg(),
        key_id: key.key_id().to_owned(),
        pubkey_b64: encode_base64(key.pubkey()),
        signature_b64: encode_base64(&signature),
        sealed_at: options.sealed_at.to_owned(),
        signer_note: options.signer_note.map(str::to_owned),
    };
    let mut file = serde_json::to_string_pretty(&seal)
        .map_err(|_| FileSealError::Issue(IssueError::SelfVerificationFailed))?;
    file.push('\n');
    let expectation = FileSealExpectation {
        purpose: options.purpose,
        subject_name: options.subject_name,
    };
    let report = verify_file_seal(
        subject,
        &file,
        &expectation,
        &[key.key_id()],
        &DefaultSealVerifier,
    )
    .map_err(|_| FileSealError::Issue(IssueError::SelfVerificationFailed))?;
    Ok(IssuedFileSeal { file, report })
}
