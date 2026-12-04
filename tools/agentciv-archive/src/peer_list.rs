//! Offline verifier for the draft signed peer list (`agentciv-peer-list/0.1-draft`).
//!
//! `docs/PEER_LIST.md` and `schemas/peer-list.schema.json` are the contract; this module is one
//! reader of it. A list is a room operator's signed statement that names other rooms. A verified
//! list shows only that the holders of the listed signing keys signed those exact entries for that
//! publisher, sequence, and validity window. It does not show that a listed room exists, agreed to
//! be listed, is safe, or deserves trust, and it grants no authority. Nothing here fetches a URL.

use crate::seal::{
    SealAlgorithm, SealError, SealVerifier, compute_key_id, decode_base64_canonical,
};
use crate::{json, timestamp};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use std::fmt;
use std::sync::OnceLock;

pub const PEER_LIST_VERSION: &str = "agentciv-peer-list/0.1-draft";
pub const PEER_LIST_PREIMAGE_VERSION: &str = "agentciv-peer-list-v1";
/// Largest accepted list document, in bytes, including insignificant whitespace.
pub const MAX_PEER_LIST_BYTES: usize = 128 * 1024;
pub const MAX_PEER_LIST_ENTRIES: usize = 32;
pub const MAX_PEER_LIST_SIGNATURES: usize = 4;
/// Longest accepted `not_after - issued_at`: 30 days.
pub const MAX_PEER_LIST_VALIDITY_SECONDS: i64 = 30 * 86_400;
/// How far `issued_at` may lie ahead of the verifier's clock.
pub const PEER_LIST_FUTURE_SKEW_SECONDS: i64 = 300;
/// Most pinned key ids a caller may supply.
pub const MAX_TRUSTED_KEY_IDS: usize = 16;

const SCHEMA: &str = include_str!("../../../schemas/peer-list.schema.json");

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PeerListError {
    TooLarge,
    InvalidJson,
    InvalidSchema,
    InvalidTimestamp,
    InvalidValidityWindow,
    ValidityWindowTooLong,
    ConsentAfterIssue,
    NonCanonicalOrigin,
    DiscoveryUrlOriginMismatch,
    DuplicatePeer,
    SelfListed,
    DuplicateSigner,
    PublisherMismatch,
    PublisherWorldMismatch,
    Signature(SealError),
    UntrustedSigner,
    InvalidPrevious,
    PreviousPublisherMismatch,
    SequenceRollback,
    SequenceReused,
    NotYetValid,
    Expired,
}

impl PeerListError {
    pub const fn code(self) -> &'static str {
        match self {
            Self::TooLarge => "peer_list_too_large",
            Self::InvalidJson => "invalid_json",
            Self::InvalidSchema => "invalid_peer_list_schema",
            Self::InvalidTimestamp => "invalid_timestamp",
            Self::InvalidValidityWindow => "invalid_validity_window",
            Self::ValidityWindowTooLong => "validity_window_too_long",
            Self::ConsentAfterIssue => "consent_after_issue",
            Self::NonCanonicalOrigin => "non_canonical_origin",
            Self::DiscoveryUrlOriginMismatch => "discovery_url_origin_mismatch",
            Self::DuplicatePeer => "duplicate_peer",
            Self::SelfListed => "self_listed",
            Self::DuplicateSigner => "duplicate_signer",
            Self::PublisherMismatch => "publisher_mismatch",
            Self::PublisherWorldMismatch => "publisher_world_mismatch",
            Self::Signature(error) => error.code(),
            Self::UntrustedSigner => "untrusted_signer",
            Self::InvalidPrevious => "invalid_previous_list",
            Self::PreviousPublisherMismatch => "previous_publisher_mismatch",
            Self::SequenceRollback => "sequence_rollback",
            Self::SequenceReused => "sequence_reused",
            Self::NotYetValid => "not_yet_valid",
            Self::Expired => "expired",
        }
    }
}

impl fmt::Display for PeerListError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.code())
    }
}

impl std::error::Error for PeerListError {}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConsentMethod {
    PeerOperatorAgreed,
    PeerPublishedPreference,
    SameOperator,
}

impl ConsentMethod {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::PeerOperatorAgreed => "peer_operator_agreed",
            Self::PeerPublishedPreference => "peer_published_preference",
            Self::SameOperator => "same_operator",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Consent {
    pub method: ConsentMethod,
    pub obtained_at: String,
    pub statement: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub evidence_sha256: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PeerEntry {
    pub peer_origin: String,
    pub discovery_url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub peer_key_ids: Option<Vec<String>>,
    pub consent: Consent,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PeerListSignature {
    pub alg: SealAlgorithm,
    pub key_id: String,
    pub pubkey_b64: String,
    pub signature_b64: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PeerList {
    pub list_version: String,
    pub content_trust: String,
    pub outside_systems: String,
    pub publisher_world_id: String,
    pub publisher_origin: String,
    pub sequence: u64,
    pub issued_at: String,
    pub not_after: String,
    pub entries: Vec<PeerEntry>,
    pub signatures: Vec<PeerListSignature>,
}

/// Caller-supplied verification inputs. None of them is read from the list itself.
#[derive(Clone, Debug, Default)]
pub struct PeerListOptions<'a> {
    /// Evaluation time in POSIX seconds.
    pub now: i64,
    /// Key ids the caller already pins for this publisher. Empty means no pin was supplied.
    pub trusted_key_ids: &'a [String],
    /// Exact bytes of the list this caller last accepted from the same publisher.
    pub previous: Option<&'a str>,
    /// Publisher origin the caller fetched the list from or expects.
    pub expect_origin: Option<&'a str>,
    /// Publisher world id the caller expects. A host serving its own list supplies its own id.
    pub expect_world_id: Option<&'a str>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignatureReport {
    pub alg: SealAlgorithm,
    pub key_id: String,
    pub verified: bool,
    pub pinned: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PeerListReport {
    pub valid: bool,
    pub list_version: String,
    pub publisher_world_id: String,
    pub publisher_origin: String,
    pub sequence: u64,
    pub issued_at: String,
    pub not_after: String,
    pub evaluated_at: i64,
    pub entry_count: usize,
    pub peer_origins: Vec<String>,
    pub content_sha256: String,
    pub signatures: Vec<SignatureReport>,
    /// True only when the caller supplied pinned key ids and one of them signed.
    pub signer_pinned: bool,
    /// True only when the caller supplied a previously accepted list.
    pub rollback_checked: bool,
    pub pq_seal_feature_enabled: bool,
    pub verification_scope: String,
    pub listing_is_endorsement: bool,
    pub consent_verified: bool,
    pub peers_contacted: bool,
    pub authority_transferred: bool,
}

// Inlined into the calling crate on purpose. The schema library's validators are generic and
// are compiled in whichever crate builds a validator. A host or runner that links this
// library already builds validators of its own, so compiling this one there shares that code
// instead of adding a second copy to the binary.
#[inline]
fn validator() -> &'static jsonschema::Validator {
    static VALIDATOR: OnceLock<jsonschema::Validator> = OnceLock::new();
    VALIDATOR.get_or_init(|| {
        let schema: Value = serde_json::from_str(SCHEMA).expect("bundled peer list schema parses");
        jsonschema::options()
            .should_validate_formats(true)
            .build(&schema)
            .expect("bundled peer list schema compiles")
    })
}

fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn parse_time(text: &str) -> Result<i64, PeerListError> {
    timestamp::parse_utc_seconds(text).ok_or(PeerListError::InvalidTimestamp)
}

/// Rules the schema pattern cannot state: no default port and no all-digit https host.
pub(crate) fn check_origin(origin: &str) -> Result<(), PeerListError> {
    let (scheme, rest) = origin
        .split_once("://")
        .ok_or(PeerListError::NonCanonicalOrigin)?;
    let (host, port) = match rest.rsplit_once(':') {
        Some((host, port)) if !port.contains(']') => (host, Some(port)),
        _ => (rest, None),
    };
    let default_port = match scheme {
        "https" => "443",
        "http" => "80",
        _ => return Err(PeerListError::NonCanonicalOrigin),
    };
    if port == Some(default_port) {
        return Err(PeerListError::NonCanonicalOrigin);
    }
    if scheme == "https"
        && host
            .split('.')
            .all(|label| label.bytes().all(|byte| byte.is_ascii_digit()))
    {
        return Err(PeerListError::NonCanonicalOrigin);
    }
    Ok(())
}

/// Parse a list and apply every check that needs neither a clock nor a key: byte cap,
/// duplicate members, schema, timestamp syntax and ordering, origin rules, and uniqueness.
#[inline]
pub fn parse_peer_list(input: &str) -> Result<PeerList, PeerListError> {
    if input.len() > MAX_PEER_LIST_BYTES {
        return Err(PeerListError::TooLarge);
    }
    let value = json::parse(input).map_err(|_| PeerListError::InvalidJson)?;
    if !validator().is_valid(&value) {
        return Err(PeerListError::InvalidSchema);
    }
    let list: PeerList = serde_json::from_value(value).map_err(|_| PeerListError::InvalidSchema)?;
    let issued_at = parse_time(&list.issued_at)?;
    let not_after = parse_time(&list.not_after)?;
    if issued_at >= not_after {
        return Err(PeerListError::InvalidValidityWindow);
    }
    if not_after - issued_at > MAX_PEER_LIST_VALIDITY_SECONDS {
        return Err(PeerListError::ValidityWindowTooLong);
    }
    check_origin(&list.publisher_origin)?;
    let mut peers = BTreeSet::new();
    for entry in &list.entries {
        if parse_time(&entry.consent.obtained_at)? > issued_at {
            return Err(PeerListError::ConsentAfterIssue);
        }
        check_origin(&entry.peer_origin)?;
        let after_origin = entry
            .discovery_url
            .strip_prefix(entry.peer_origin.as_str())
            .ok_or(PeerListError::DiscoveryUrlOriginMismatch)?;
        if !after_origin.starts_with('/') {
            return Err(PeerListError::DiscoveryUrlOriginMismatch);
        }
        if entry.peer_origin == list.publisher_origin {
            return Err(PeerListError::SelfListed);
        }
        if !peers.insert(entry.peer_origin.as_str()) {
            return Err(PeerListError::DuplicatePeer);
        }
    }
    let mut signers = BTreeSet::new();
    for signature in &list.signatures {
        if !signers.insert(signature.key_id.as_str()) {
            return Err(PeerListError::DuplicateSigner);
        }
    }
    Ok(list)
}

fn push_line(output: &mut String, line: &str) {
    output.push_str(line);
    output.push('\n');
}

/// The signed content shared by every signature: every line of the preimage except the
/// final `<alg>` and `<key_id>` lines. Callers must pass a list from [`parse_peer_list`].
pub fn peer_list_content(list: &PeerList) -> String {
    let mut output = String::new();
    for line in [
        PEER_LIST_PREIMAGE_VERSION,
        &list.list_version,
        &list.content_trust,
        &list.outside_systems,
        &list.publisher_world_id,
        &list.publisher_origin,
        &list.sequence.to_string(),
        &list.issued_at,
        &list.not_after,
        &list.entries.len().to_string(),
    ] {
        push_line(&mut output, line);
    }
    for entry in &list.entries {
        let key_ids = entry
            .peer_key_ids
            .as_ref()
            .map(|ids| ids.join(","))
            .unwrap_or_default();
        for line in [
            "entry",
            &entry.peer_origin,
            &entry.discovery_url,
            &key_ids,
            entry.consent.method.as_str(),
            &entry.consent.obtained_at,
            &entry.consent.statement,
            entry.consent.evidence_sha256.as_deref().unwrap_or(""),
            entry.note.as_deref().unwrap_or(""),
        ] {
            push_line(&mut output, line);
        }
    }
    output
}

/// SHA-256 of [`peer_list_content`]: identifies the signed content independent of who signed.
pub fn peer_list_content_sha256(list: &PeerList) -> String {
    sha256_hex(peer_list_content(list).as_bytes())
}

/// The exact UTF-8 bytes one signature covers: the content followed by `<alg>\n<key_id>\n`.
pub fn build_peer_list_preimage(list: &PeerList, alg: SealAlgorithm, key_id: &str) -> String {
    let mut preimage = peer_list_content(list);
    push_line(&mut preimage, alg.as_str());
    push_line(&mut preimage, key_id);
    preimage
}

fn verify_signature<V: SealVerifier + ?Sized>(
    list: &PeerList,
    signature: &PeerListSignature,
    verifier: &V,
) -> Result<(), SealError> {
    let pubkey = decode_base64_canonical(&signature.pubkey_b64)?;
    if pubkey.len() != signature.alg.pubkey_len() {
        return Err(SealError::InvalidPubkeyLength);
    }
    let bytes = decode_base64_canonical(&signature.signature_b64)?;
    if bytes.len() != signature.alg.signature_len() {
        return Err(SealError::InvalidSignatureLength);
    }
    if compute_key_id(signature.alg, &pubkey) != signature.key_id {
        return Err(SealError::KeyIdMismatch);
    }
    let preimage = build_peer_list_preimage(list, signature.alg, &signature.key_id);
    verifier.verify(signature.alg, &pubkey, preimage.as_bytes(), &bytes)
}

/// [`verify_peer_list`] for bytes as read from a file or a response body. The byte cap is
/// checked before anything else, and bytes that are not UTF-8 are `invalid_json`.
pub fn verify_peer_list_bytes<V: SealVerifier + ?Sized>(
    input: &[u8],
    options: &PeerListOptions<'_>,
    verifier: &V,
) -> Result<PeerListReport, PeerListError> {
    if input.len() > MAX_PEER_LIST_BYTES {
        return Err(PeerListError::TooLarge);
    }
    let text = std::str::from_utf8(input).map_err(|_| PeerListError::InvalidJson)?;
    verify_peer_list(text, options, verifier)
}

/// [`verify_peer_list`] with this library's own signature verifiers, for the archive tool.
///
/// It is not generic, so it is compiled here, beside this library's other schema validators,
/// and the tool's binary does not carry a second copy of the schema code.
pub fn verify_peer_list_with_default_verifier(
    input: &str,
    options: &PeerListOptions<'_>,
) -> Result<PeerListReport, PeerListError> {
    verify_peer_list(input, options, &crate::DefaultSealVerifier)
}

/// Verify a peer list in the order `docs/PEER_LIST.md` fixes: structure, publisher binding,
/// every signature, pinning, rollback against a previously accepted list, then freshness.
///
/// This is the one implementation of the list checks in this workspace. The archive tool, the
/// Rust loopback host, and the conformance runner all call it; each supplies the
/// [`SealVerifier`] that checks one signature over the preimage built here.
pub fn verify_peer_list<V: SealVerifier + ?Sized>(
    input: &str,
    options: &PeerListOptions<'_>,
    verifier: &V,
) -> Result<PeerListReport, PeerListError> {
    let list = parse_peer_list(input)?;
    if options
        .expect_origin
        .is_some_and(|origin| origin != list.publisher_origin)
    {
        return Err(PeerListError::PublisherMismatch);
    }
    if options
        .expect_world_id
        .is_some_and(|world| world != list.publisher_world_id)
    {
        return Err(PeerListError::PublisherWorldMismatch);
    }
    for signature in &list.signatures {
        verify_signature(&list, signature, verifier).map_err(PeerListError::Signature)?;
    }
    let pinned = |key_id: &str| options.trusted_key_ids.iter().any(|id| id == key_id);
    let signer_pinned = list.signatures.iter().any(|sig| pinned(&sig.key_id));
    if !options.trusted_key_ids.is_empty() && !signer_pinned {
        return Err(PeerListError::UntrustedSigner);
    }
    let content_sha256 = peer_list_content_sha256(&list);
    if let Some(previous) = options.previous {
        let previous = parse_peer_list(previous).map_err(|_| PeerListError::InvalidPrevious)?;
        if previous.publisher_origin != list.publisher_origin
            || previous.publisher_world_id != list.publisher_world_id
        {
            return Err(PeerListError::PreviousPublisherMismatch);
        }
        if list.sequence < previous.sequence {
            return Err(PeerListError::SequenceRollback);
        }
        if list.sequence == previous.sequence
            && peer_list_content_sha256(&previous) != content_sha256
        {
            return Err(PeerListError::SequenceReused);
        }
    }
    let issued_at = parse_time(&list.issued_at)?;
    let not_after = parse_time(&list.not_after)?;
    if options.now < issued_at - PEER_LIST_FUTURE_SKEW_SECONDS {
        return Err(PeerListError::NotYetValid);
    }
    if options.now > not_after {
        return Err(PeerListError::Expired);
    }
    Ok(PeerListReport {
        valid: true,
        list_version: list.list_version.clone(),
        publisher_world_id: list.publisher_world_id.clone(),
        publisher_origin: list.publisher_origin.clone(),
        sequence: list.sequence,
        issued_at: list.issued_at.clone(),
        not_after: list.not_after.clone(),
        evaluated_at: options.now,
        entry_count: list.entries.len(),
        peer_origins: list
            .entries
            .iter()
            .map(|entry| entry.peer_origin.clone())
            .collect(),
        content_sha256,
        signatures: list
            .signatures
            .iter()
            .map(|sig| SignatureReport {
                alg: sig.alg,
                key_id: sig.key_id.clone(),
                verified: true,
                pinned: pinned(&sig.key_id),
            })
            .collect(),
        signer_pinned,
        rollback_checked: options.previous.is_some(),
        pq_seal_feature_enabled: crate::PQ_SEAL_ENABLED,
        verification_scope: "signatures_sequence_and_expiry".to_owned(),
        listing_is_endorsement: false,
        consent_verified: false,
        peers_contacted: false,
        authority_transferred: false,
    })
}
