//! Renewal seals, caller-supplied weak-algorithm policy, and seal chain verification.
//!
//! A renewal seal is a detached sidecar that signs a new preimage committing to the exact
//! bytes of the previous link (the original seal file or an earlier renewal file), so it covers
//! that link's signature and any time anchor it carries. A chain is
//! `seal, renewal_1, ..., renewal_n` with each renewal's `prior_seal_sha256` equal to
//! `SHA-256` of the previous file's exact bytes.
//!
//! The policy is local configuration supplied by the caller. It marks algorithms as weak from
//! a date and lists the trust roots for time anchors. Nothing in a seal or record can change it.
//!
//! Policy rule, evaluated at a caller-chosen evaluation time `E`:
//!
//! - A link whose signature algorithm is not weak at `E` needs nothing more.
//! - A link whose signature algorithm became weak at `D <= E` counts only if a later renewal
//!   `k` has a trustworthy time attestation `t < D`, and `k`'s own signature algorithm was not
//!   weak at `t`. The renewal commits to the earlier link's bytes, so the attestation shows
//!   those bytes, including the old signature, existed before `D`.
//! - A time attestation is trustworthy at `E` when its own algorithm was not weak at its time
//!   and either is not weak at `E` or is itself covered, by the same rule, by a later renewal
//!   attested before that algorithm's weak date. An anchor is a signature too, so an Ed25519
//!   anchor stops counting once the policy marks `ed25519` weak, unless a later renewal covers it.
//! - A signer-claimed `sealed_at` never counts as time evidence.

use crate::json;
use crate::seal::{
    MAX_SEAL_BYTES, RootDigestSummary, SealAlgorithm, SealError, SealVerifier, SignedFields,
    TimeAnchor, TimeAnchorKind, check_seal_against, check_signed_fields, compute_root_digest,
    compute_seal_preimage_sha256, decode_base64_canonical, validate_time_anchor,
};
use crate::time_anchor::{
    AnchorOutcome, RoughtimeServerKey, TimeAnchorTrust, TimeAttestation, anchor_outcome, parse_vkey,
};
use crate::timestamp::{format_utc_seconds, parse_utc_seconds};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::fmt;
use std::sync::OnceLock;

pub const RENEWAL_VERSION: &str = "agentciv-archive-seal-renewal/0.1-draft";
pub const RENEWAL_PREIMAGE_VERSION: &str = "agentciv-archive-renewal-v1";
pub const POLICY_VERSION: &str = "agentciv-archive-seal-policy/0.1-draft";
/// Maximum renewals after the original seal in one chain.
pub const MAX_RENEWALS: usize = 16;
pub const MAX_POLICY_BYTES: usize = 64 * 1024;

pub const POLICY_NOT_WEAK: &str = "algorithm_not_weak";
pub const POLICY_PROTECTED: &str = "protected_by_renewal";
pub const POLICY_UNPROTECTED: &str = "unprotected";
pub const FAILURE_NO_LATER_RENEWAL: &str = "no_later_renewal";
pub const FAILURE_NOT_ANCHORED: &str = "renewal_time_not_anchored";
pub const FAILURE_ANCHOR_ALGORITHM_WEAK: &str = "time_anchor_algorithm_weak";
pub const FAILURE_RENEWAL_ALGORITHM_WEAK: &str = "renewal_algorithm_weak_when_made";
pub const FAILURE_AFTER_WEAK_DATE: &str = "renewal_after_weak_date";
pub const TIME_BASIS_ANCHOR: &str = "verified_time_anchor";
pub const TIME_BASIS_SIGNER: &str = "signer_claimed";

const RENEWAL_SCHEMA: &str = include_str!("../../../schemas/archive-seal-renewal.schema.json");
const POLICY_SCHEMA: &str = include_str!("../../../schemas/archive-seal-policy.schema.json");

fn compile(schema: &str) -> jsonschema::Validator {
    let schema: Value = serde_json::from_str(schema).expect("bundled schema parses");
    jsonschema::options()
        .should_validate_formats(true)
        .build(&schema)
        .expect("bundled schema compiles")
}

fn renewal_validator() -> &'static jsonschema::Validator {
    static VALIDATOR: OnceLock<jsonschema::Validator> = OnceLock::new();
    VALIDATOR.get_or_init(|| compile(RENEWAL_SCHEMA))
}

fn policy_validator() -> &'static jsonschema::Validator {
    static VALIDATOR: OnceLock<jsonschema::Validator> = OnceLock::new();
    VALIDATOR.get_or_init(|| compile(POLICY_SCHEMA))
}

fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// A detached renewal seal over an archive bundle root and the exact bytes of a prior link.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ArchiveSealRenewal {
    pub renewal_version: String,
    pub bundle_sha256: String,
    pub root_digest_sha256: String,
    pub preimage_version: String,
    pub prior_seal_sha256: String,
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

/// Build the fixed-order ASCII renewal preimage:
/// `agentciv-archive-renewal-v1\n<bundle_sha256>\n<root_digest_sha256>\n<prior_seal_sha256>\n<alg>\n<key_id>\n<sealed_at>\n`.
pub fn build_renewal_preimage(
    bundle_sha256: &str,
    root_digest_sha256: &str,
    prior_seal_sha256: &str,
    alg: SealAlgorithm,
    key_id: &str,
    sealed_at: &str,
) -> String {
    format!(
        "{RENEWAL_PREIMAGE_VERSION}\n{bundle_sha256}\n{root_digest_sha256}\n{prior_seal_sha256}\n{}\n{key_id}\n{sealed_at}\n",
        alg.as_str()
    )
}

/// SHA-256 (lowercase hex) of the exact bytes of a seal or renewal file.
pub fn seal_file_sha256(file_bytes: &str) -> String {
    sha256_hex(file_bytes.as_bytes())
}

// ---------------------------------------------------------------------------
// Policy
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PolicyDocument {
    #[serde(rename = "policy_version")]
    _policy_version: String,
    evaluation_time: Option<String>,
    #[serde(default)]
    weak_algorithms: Vec<WeakAlgorithmDocument>,
    #[serde(default)]
    time_anchor_trust: TrustDocument,
    #[serde(default)]
    required_seal_keys: Vec<RequiredKeyDocument>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RequiredKeyDocument {
    alg: SealAlgorithm,
    key_id: String,
    #[serde(rename = "note")]
    _note: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WeakAlgorithmDocument {
    alg: String,
    weak_after: String,
    #[serde(rename = "note")]
    _note: Option<String>,
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct TrustDocument {
    #[serde(default)]
    checkpoint_vkeys: Vec<String>,
    #[serde(default)]
    roughtime_servers: Vec<RoughtimeDocument>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RoughtimeDocument {
    name: String,
    public_key_b64: String,
}

/// A seal key the verifier requires in a seal set: an algorithm and a `key_id`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RequiredSealKey {
    pub alg: SealAlgorithm,
    pub key_id: String,
}

/// Caller-supplied verification policy: weak-algorithm dates, time-anchor trust roots, and
/// optionally the keys a seal set must carry.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SealPolicy {
    /// Optional fixed evaluation time (POSIX seconds) for reproducible verification.
    pub evaluation_time: Option<i64>,
    /// `(algorithm name, weak from POSIX seconds)`. Names are seal algorithms or `ml-dsa-44`.
    pub weak_algorithms: Vec<(String, i64)>,
    pub trust: TimeAnchorTrust,
    /// Keys pinned by the verifier for `verify_seal_set`. Empty for single-seal and chain
    /// policies; `verify_seal_chain` refuses a policy that names any, because accepting one
    /// chain would let the other members be stripped.
    pub required_seal_keys: Vec<RequiredSealKey>,
}

impl SealPolicy {
    /// The time from which `alg` is weak, if the policy marks it.
    pub fn weak_after(&self, alg: &str) -> Option<i64> {
        self.weak_algorithms
            .iter()
            .find(|(name, _)| name == alg)
            .map(|(_, when)| *when)
    }

    pub(crate) fn weak_at(&self, alg: &str, time: i64) -> bool {
        self.weak_after(alg).is_some_and(|when| when <= time)
    }
}

/// Parse and validate a policy document (`schemas/archive-seal-policy.schema.json`).
pub fn parse_seal_policy(input: &str) -> Result<SealPolicy, SealError> {
    if input.len() > MAX_POLICY_BYTES {
        return Err(SealError::PolicyTooLarge);
    }
    let value = json::parse(input).map_err(|_| SealError::InvalidJson)?;
    if !policy_validator().is_valid(&value) {
        return Err(SealError::InvalidPolicy);
    }
    let document: PolicyDocument =
        serde_json::from_value(value).map_err(|_| SealError::InvalidPolicy)?;
    let evaluation_time = document
        .evaluation_time
        .as_deref()
        .map(|text| parse_utc_seconds(text).ok_or(SealError::InvalidEvaluationTime))
        .transpose()?;
    let mut weak_algorithms: Vec<(String, i64)> = Vec::new();
    for entry in document.weak_algorithms {
        let when = parse_utc_seconds(&entry.weak_after).ok_or(SealError::InvalidPolicy)?;
        if weak_algorithms.iter().any(|(name, _)| *name == entry.alg) {
            return Err(SealError::InvalidPolicy);
        }
        weak_algorithms.push((entry.alg, when));
    }
    let mut trust = TimeAnchorTrust::default();
    for vkey in &document.time_anchor_trust.checkpoint_vkeys {
        let key = parse_vkey(vkey)?;
        if trust
            .checkpoint_keys
            .iter()
            .any(|existing| existing.name == key.name && existing.key_id == key.key_id)
        {
            return Err(SealError::InvalidTrustRoot);
        }
        trust.checkpoint_keys.push(key);
    }
    for server in document.time_anchor_trust.roughtime_servers {
        let public_key: [u8; 32] = decode_base64_canonical(&server.public_key_b64)
            .map_err(|_| SealError::InvalidTrustRoot)?
            .try_into()
            .map_err(|_| SealError::InvalidTrustRoot)?;
        if trust
            .roughtime_servers
            .iter()
            .any(|existing| existing.name == server.name)
        {
            return Err(SealError::InvalidTrustRoot);
        }
        trust.roughtime_servers.push(RoughtimeServerKey {
            name: server.name,
            public_key,
        });
    }
    let mut required_seal_keys: Vec<RequiredSealKey> = Vec::new();
    for entry in document.required_seal_keys {
        if required_seal_keys
            .iter()
            .any(|existing| existing.key_id == entry.key_id)
        {
            return Err(SealError::InvalidPolicy);
        }
        required_seal_keys.push(RequiredSealKey {
            alg: entry.alg,
            key_id: entry.key_id,
        });
    }
    Ok(SealPolicy {
        evaluation_time,
        weak_algorithms,
        trust,
        required_seal_keys,
    })
}

// ---------------------------------------------------------------------------
// Policy evaluation (pure)
// ---------------------------------------------------------------------------

/// The evidence one chain link contributes to policy evaluation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LinkEvidence {
    pub signature_algorithm: SealAlgorithm,
    /// Verified time attestations from this link's anchor (empty when none verified).
    pub attestations: Vec<TimeAttestation>,
}

/// Policy outcome for one link.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LinkPolicyResult {
    pub status: &'static str,
    pub signature_algorithm_weak_after: Option<i64>,
    pub protected_by_link: Option<usize>,
    pub failure: Option<&'static str>,
}

fn protector(
    links: &[LinkEvidence],
    trusted: &[Vec<bool>],
    policy: &SealPolicy,
    after: usize,
    deadline: i64,
) -> Option<usize> {
    (after + 1..links.len()).find(|&k| {
        links[k]
            .attestations
            .iter()
            .zip(&trusted[k])
            .any(|(attestation, ok)| {
                *ok && attestation.unix_seconds < deadline
                    && !policy.weak_at(
                        links[k].signature_algorithm.as_str(),
                        attestation.unix_seconds,
                    )
            })
    })
}

fn failure_reason(
    links: &[LinkEvidence],
    trusted: &[Vec<bool>],
    policy: &SealPolicy,
    index: usize,
    deadline: i64,
) -> &'static str {
    if index + 1 == links.len() {
        return FAILURE_NO_LATER_RENEWAL;
    }
    let ranked = [
        FAILURE_NOT_ANCHORED,
        FAILURE_ANCHOR_ALGORITHM_WEAK,
        FAILURE_RENEWAL_ALGORITHM_WEAK,
        FAILURE_AFTER_WEAK_DATE,
    ];
    let mut best = 0;
    for k in index + 1..links.len() {
        for (attestation, ok) in links[k].attestations.iter().zip(&trusted[k]) {
            let rank = if !ok {
                1
            } else if policy.weak_at(
                links[k].signature_algorithm.as_str(),
                attestation.unix_seconds,
            ) {
                2
            } else if attestation.unix_seconds >= deadline {
                3
            } else {
                0
            };
            best = best.max(rank);
        }
    }
    ranked[best]
}

/// Evaluate the weak-algorithm policy over a verified chain at `evaluation_time`.
pub fn evaluate_renewal_policy(
    links: &[LinkEvidence],
    policy: &SealPolicy,
    evaluation_time: i64,
) -> Vec<LinkPolicyResult> {
    let mut trusted: Vec<Vec<bool>> = vec![Vec::new(); links.len()];
    for j in (0..links.len()).rev() {
        let flags: Vec<bool> = links[j]
            .attestations
            .iter()
            .map(|attestation| {
                let alg = attestation.algorithm.as_str();
                if policy.weak_at(alg, attestation.unix_seconds) {
                    false
                } else {
                    match policy.weak_after(alg) {
                        Some(deadline) if deadline <= evaluation_time => {
                            protector(links, &trusted, policy, j, deadline).is_some()
                        }
                        _ => true,
                    }
                }
            })
            .collect();
        trusted[j] = flags;
    }
    links
        .iter()
        .enumerate()
        .map(|(index, link)| {
            let weak_after = policy.weak_after(link.signature_algorithm.as_str());
            match weak_after {
                Some(deadline) if deadline <= evaluation_time => {
                    match protector(links, &trusted, policy, index, deadline) {
                        Some(k) => LinkPolicyResult {
                            status: POLICY_PROTECTED,
                            signature_algorithm_weak_after: weak_after,
                            protected_by_link: Some(k),
                            failure: None,
                        },
                        None => LinkPolicyResult {
                            status: POLICY_UNPROTECTED,
                            signature_algorithm_weak_after: weak_after,
                            protected_by_link: None,
                            failure: Some(failure_reason(links, &trusted, policy, index, deadline)),
                        },
                    }
                }
                _ => LinkPolicyResult {
                    status: POLICY_NOT_WEAK,
                    signature_algorithm_weak_after: weak_after,
                    protected_by_link: None,
                    failure: None,
                },
            }
        })
        .collect()
}

// ---------------------------------------------------------------------------
// Chain verification
// ---------------------------------------------------------------------------

/// A chain failure with the zero-based link index (0 is the original seal).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ChainError {
    pub link_index: usize,
    pub error: SealError,
}

impl fmt::Display for ChainError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "{} (link {})",
            self.error.code(),
            self.link_index
        )
    }
}

impl std::error::Error for ChainError {}

/// Per-link chain report.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChainLinkReport {
    pub index: usize,
    /// `seal` or `renewal`.
    pub kind: String,
    pub file_sha256: String,
    pub prior_seal_sha256: Option<String>,
    pub alg: SealAlgorithm,
    pub key_id: String,
    /// The signer's own claim; never used as time evidence.
    pub sealed_at: String,
    pub preimage_sha256: String,
    pub cryptographic_signature_verified: bool,
    pub time_anchor_present: bool,
    pub time_anchor_kind: Option<TimeAnchorKind>,
    pub time_anchor_verification: String,
    pub time_anchor_verification_error: Option<String>,
    pub time_anchor_attestations: Vec<TimeAttestation>,
    /// `verified_time_anchor` or `signer_claimed`.
    pub time_basis: String,
    pub signature_algorithm_weak_after: Option<String>,
    /// `algorithm_not_weak`, `protected_by_renewal`, or `unprotected`.
    pub policy_status: String,
    pub protected_by_link: Option<usize>,
    pub policy_failure: Option<String>,
}

/// Whole-chain report.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SealChainReport {
    pub chain_verified: bool,
    pub policy_satisfied: bool,
    pub evaluation_time: String,
    pub bundle_sha256: String,
    pub root_digest_sha256: String,
    pub record_count: usize,
    pub chain_length: usize,
    pub links: Vec<ChainLinkReport>,
    pub verification_scope: String,
    pub pq_seal_feature_enabled: bool,
    pub source_authenticity: String,
    pub authority_transferred: bool,
}

pub(crate) struct CheckedLink {
    kind: &'static str,
    file_sha256: String,
    prior_seal_sha256: Option<String>,
    alg: SealAlgorithm,
    key_id: String,
    sealed_at: String,
    preimage_sha256: String,
    anchor_kind: Option<TimeAnchorKind>,
    anchor: AnchorOutcome,
}

pub(crate) fn parse_renewal_document(input: &str) -> Result<ArchiveSealRenewal, SealError> {
    if input.len() > MAX_SEAL_BYTES {
        return Err(SealError::SealTooLarge);
    }
    let value = json::parse(input).map_err(|_| SealError::InvalidJson)?;
    if !renewal_validator().is_valid(&value) {
        return Err(SealError::InvalidRenewalSchema);
    }
    serde_json::from_value(value).map_err(|_| SealError::InvalidRenewalSchema)
}

/// Check one renewal link. With `trust = None` a present anchor is checked for structure and
/// digest binding only (`not_attempted`), as the issuing self-check needs.
pub(crate) fn check_renewal<V: SealVerifier + ?Sized>(
    summary: &RootDigestSummary,
    input: &str,
    expected_prior: &str,
    verifier: &V,
    trust: Option<&TimeAnchorTrust>,
) -> Result<CheckedLink, SealError> {
    let renewal = parse_renewal_document(input)?;
    let (pubkey, signature) = check_signed_fields(
        summary,
        &SignedFields {
            bundle_sha256: &renewal.bundle_sha256,
            root_digest_sha256: &renewal.root_digest_sha256,
            alg: renewal.alg,
            key_id: &renewal.key_id,
            pubkey_b64: &renewal.pubkey_b64,
            signature_b64: &renewal.signature_b64,
            signer_note: renewal.signer_note.as_deref(),
        },
    )?;
    if renewal.prior_seal_sha256 != expected_prior {
        return Err(SealError::RenewalPriorSealMismatch);
    }
    let preimage = build_renewal_preimage(
        &renewal.bundle_sha256,
        &renewal.root_digest_sha256,
        &renewal.prior_seal_sha256,
        renewal.alg,
        &renewal.key_id,
        &renewal.sealed_at,
    );
    let preimage_sha256 = compute_seal_preimage_sha256(&preimage);
    if let Some(anchor) = &renewal.time_anchor {
        validate_time_anchor(anchor, &preimage_sha256)?;
    }
    verifier.verify(renewal.alg, &pubkey, preimage.as_bytes(), &signature)?;
    let anchor = anchor_outcome(renewal.time_anchor.as_ref(), trust);
    if let Some(error) = anchor.failure() {
        return Err(error);
    }
    Ok(CheckedLink {
        kind: "renewal",
        file_sha256: seal_file_sha256(input),
        prior_seal_sha256: Some(renewal.prior_seal_sha256),
        alg: renewal.alg,
        key_id: renewal.key_id,
        sealed_at: renewal.sealed_at,
        preimage_sha256,
        anchor_kind: renewal.time_anchor.as_ref().map(|anchor| anchor.kind),
        anchor,
    })
}

fn check_original<V: SealVerifier + ?Sized>(
    summary: &RootDigestSummary,
    input: &str,
    verifier: &V,
    trust: &TimeAnchorTrust,
) -> Result<CheckedLink, SealError> {
    let checked = check_seal_against(summary.clone(), input)?;
    verifier.verify(
        checked.seal.alg,
        &checked.pubkey,
        checked.preimage.as_bytes(),
        &checked.signature,
    )?;
    let anchor = anchor_outcome(checked.seal.time_anchor.as_ref(), Some(trust));
    if let Some(error) = anchor.failure() {
        return Err(error);
    }
    Ok(CheckedLink {
        kind: "seal",
        file_sha256: seal_file_sha256(input),
        prior_seal_sha256: None,
        alg: checked.seal.alg,
        key_id: checked.seal.key_id,
        sealed_at: checked.seal.sealed_at,
        preimage_sha256: compute_seal_preimage_sha256(&checked.preimage),
        anchor_kind: checked.seal.time_anchor.as_ref().map(|anchor| anchor.kind),
        anchor,
    })
}

/// Verify `seal, renewals...` (in order) over `bundle_input`, then evaluate `policy` at
/// `evaluation_time` (POSIX seconds).
///
/// Every link must pass structural checks and signature verification, each renewal must name
/// the exact SHA-256 of the previous file's bytes, and any time anchor from a trusted
/// authority must verify. These failures return `Err` with the link index. A chain that
/// verifies but does not satisfy the policy returns `Ok` with `policy_satisfied = false` and
/// a per-link `policy_failure`.
///
/// A policy with `required_seal_keys` is refused with
/// `seal_set_policy_requires_verify_seal_set`: use [`crate::verify_seal_set`].
pub fn verify_seal_chain<V: SealVerifier + ?Sized>(
    bundle_input: &str,
    seal_input: &str,
    renewal_inputs: &[&str],
    policy: &SealPolicy,
    evaluation_time: i64,
    verifier: &V,
) -> Result<SealChainReport, ChainError> {
    if !policy.required_seal_keys.is_empty() {
        return Err(ChainError {
            link_index: 0,
            error: SealError::SealSetPolicyNeedsSetVerification,
        });
    }
    // Same check order as before seal sets existed: chain length, evaluation time, bundle.
    if renewal_inputs.len() > MAX_RENEWALS {
        return Err(ChainError {
            link_index: MAX_RENEWALS + 1,
            error: SealError::RenewalChainTooLong,
        });
    }
    if format_utc_seconds(evaluation_time).is_none() {
        return Err(ChainError {
            link_index: 0,
            error: SealError::InvalidEvaluationTime,
        });
    }
    let summary = compute_root_digest(bundle_input).map_err(|error| ChainError {
        link_index: 0,
        error,
    })?;
    verify_chain_with_summary(
        &summary,
        seal_input,
        renewal_inputs,
        policy,
        evaluation_time,
        verifier,
    )
}

/// [`verify_seal_chain`] over an already validated bundle summary, without the seal-set
/// refusal. Used by the seal-set verifier for each member.
pub(crate) fn verify_chain_with_summary<V: SealVerifier + ?Sized>(
    summary: &RootDigestSummary,
    seal_input: &str,
    renewal_inputs: &[&str],
    policy: &SealPolicy,
    evaluation_time: i64,
    verifier: &V,
) -> Result<SealChainReport, ChainError> {
    let at = |link_index: usize| move |error: SealError| ChainError { link_index, error };
    if renewal_inputs.len() > MAX_RENEWALS {
        return Err(at(MAX_RENEWALS + 1)(SealError::RenewalChainTooLong));
    }
    let evaluation_text =
        format_utc_seconds(evaluation_time).ok_or(at(0)(SealError::InvalidEvaluationTime))?;
    let summary = summary.clone();
    let files: Vec<&str> = std::iter::once(seal_input)
        .chain(renewal_inputs.iter().copied())
        .collect();
    let hashes: Vec<String> = files.iter().map(|file| seal_file_sha256(file)).collect();
    for (index, hash) in hashes.iter().enumerate() {
        if hashes[..index].contains(hash) {
            return Err(at(index)(SealError::RenewalChainCycle));
        }
    }
    let mut checked =
        vec![check_original(&summary, seal_input, verifier, &policy.trust).map_err(at(0))?];
    for (offset, input) in renewal_inputs.iter().enumerate() {
        let index = offset + 1;
        checked.push(
            check_renewal(
                &summary,
                input,
                &hashes[index - 1],
                verifier,
                Some(&policy.trust),
            )
            .map_err(at(index))?,
        );
    }
    let evidence: Vec<LinkEvidence> = checked
        .iter()
        .map(|link| LinkEvidence {
            signature_algorithm: link.alg,
            attestations: link.anchor.attestations.clone(),
        })
        .collect();
    let results = evaluate_renewal_policy(&evidence, policy, evaluation_time);
    let policy_satisfied = results
        .iter()
        .all(|result| result.status != POLICY_UNPROTECTED);
    let links = checked
        .into_iter()
        .zip(results)
        .enumerate()
        .map(|(index, (link, result))| ChainLinkReport {
            index,
            kind: link.kind.to_owned(),
            file_sha256: link.file_sha256,
            prior_seal_sha256: link.prior_seal_sha256,
            alg: link.alg,
            key_id: link.key_id,
            sealed_at: link.sealed_at,
            preimage_sha256: link.preimage_sha256,
            cryptographic_signature_verified: true,
            time_anchor_present: link.anchor_kind.is_some(),
            time_anchor_kind: link.anchor_kind,
            time_anchor_verification: link.anchor.status.to_owned(),
            time_anchor_verification_error: link.anchor.error.map(|e| e.code().to_owned()),
            time_basis: if link.anchor.is_verified() {
                TIME_BASIS_ANCHOR
            } else {
                TIME_BASIS_SIGNER
            }
            .to_owned(),
            time_anchor_attestations: link.anchor.attestations,
            signature_algorithm_weak_after: result
                .signature_algorithm_weak_after
                .and_then(format_utc_seconds),
            policy_status: result.status.to_owned(),
            protected_by_link: result.protected_by_link,
            policy_failure: result.failure.map(str::to_owned),
        })
        .collect::<Vec<_>>();
    Ok(SealChainReport {
        chain_verified: true,
        policy_satisfied,
        evaluation_time: evaluation_text,
        bundle_sha256: summary.bundle_sha256,
        root_digest_sha256: summary.root_digest_sha256,
        record_count: summary.record_count,
        chain_length: links.len(),
        links,
        verification_scope: "structure_signatures_chain_time_anchors_and_policy".to_owned(),
        pq_seal_feature_enabled: crate::seal_crypto::PQ_SEAL_ENABLED,
        source_authenticity: "key_possession_verified_only".to_owned(),
        authority_transferred: false,
    })
}
