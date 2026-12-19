//! Offline issuing and verification of signed peer referral revocation lists
//! (`agentciv-peer-referral-revocation/0.1-draft`).
//!
//! A referrer that issued a signed referral (`agentciv-peer-referral/0.1-draft`) can publish a
//! signed revocation list naming `referral_id`s withdrawn before their `expires_at` timestamp.
//! The list is signed by the same referrer key id that signed the referrals.
//!
//! A revocation list does not recall copies held by readers who do not consult it, grants no
//! access, establishes no identity, and transfers no authority.

use crate::issue::{IssueError, MlDsaRandomness, SealKey};
use crate::referral::{
    MAX_REFERRAL_VALIDITY_SECONDS, MAX_TRUSTED_KEY_IDS, REFERRAL_FUTURE_SKEW_SECONDS,
    referral_algorithm_allowed,
};
use crate::seal::{
    SealAlgorithm, SealError, SealVerifier, compute_key_id, decode_base64_canonical, encode_base64,
};
use crate::seal_crypto::{DefaultSealVerifier, PQ_SEAL_ENABLED};
use crate::{json, timestamp};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::HashSet;
use std::fmt;
use std::sync::OnceLock;

pub const REVOCATION_VERSION: &str = "agentciv-peer-referral-revocation/0.1-draft";
pub const REVOCATION_PREIMAGE_V1: &str = "agentciv-peer-referral-revocation-v1";
pub const MAX_REVOCATION_BYTES: usize = 64 * 1024;
pub const MAX_REVOKED_ENTRIES: usize = 256;

const SCHEMA: &str = include_str!("../../../schemas/peer-referral-revocation.schema.json");

/// A refusal to accept a referral revocation list. Codes are stable snake_case strings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RevocationError {
    TooLarge,
    InvalidJson,
    DuplicateMember,
    UnknownAlgorithm,
    InvalidSchema,
    InvalidTimestamp,
    InvalidValidityWindow,
    ValidityWindowTooLong,
    DuplicateEntry,
    Signature(SealError),
    PinRequired,
    UntrustedReferrer,
    NotYetValid,
    Expired,
    InvalidPrevious,
    Rollback,
    SequenceReused,
}

impl RevocationError {
    pub const fn code(self) -> &'static str {
        match self {
            Self::TooLarge => "revocation_list_too_large",
            Self::InvalidJson => "invalid_json",
            Self::DuplicateMember => "revocation_duplicate_member",
            Self::UnknownAlgorithm => "revocation_unknown_algorithm",
            Self::InvalidSchema => "invalid_revocation_schema",
            Self::InvalidTimestamp => "invalid_timestamp",
            Self::InvalidValidityWindow => "invalid_validity_window",
            Self::ValidityWindowTooLong => "validity_window_too_long",
            Self::DuplicateEntry => "revocation_duplicate_entry",
            Self::Signature(error) => error.code(),
            Self::PinRequired => "referral_pin_required",
            Self::UntrustedReferrer => "untrusted_referrer",
            Self::NotYetValid => "not_yet_valid",
            Self::Expired => "revocation_list_expired",
            Self::InvalidPrevious => "invalid_previous_revocation_list",
            Self::Rollback => "revocation_list_rollback",
            Self::SequenceReused => "revocation_sequence_reused",
        }
    }
}

impl fmt::Display for RevocationError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.code())
    }
}

impl std::error::Error for RevocationError {}

/// One revoked referral id inside a signed revocation list.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RevokedEntry {
    pub referral_id: String,
    pub revoked_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

/// One signed peer referral revocation list.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReferralRevocationList {
    pub revocation_version: String,
    pub content_trust: String,
    pub outside_systems: String,
    pub sequence: u64,
    pub issued_at: String,
    pub not_after: String,
    pub revoked: Vec<RevokedEntry>,
    pub alg: SealAlgorithm,
    pub referrer_key_id: String,
    pub referrer_pubkey_b64: String,
    pub signature_b64: String,
}

/// A revocation list before signing: every member except the four the key supplies.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
struct RevocationDraft {
    revocation_version: String,
    content_trust: String,
    outside_systems: String,
    sequence: u64,
    issued_at: String,
    not_after: String,
    revoked: Vec<RevokedEntry>,
}

/// Caller-supplied verification options for a revocation list.
#[derive(Clone, Copy, Debug, Default)]
pub struct RevocationOptions<'a> {
    pub now: i64,
    pub trusted_key_ids: &'a [String],
}

/// Public verification report for a signed revocation list.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RevocationReport {
    pub valid: bool,
    pub revocation_version: String,
    pub content_trust: String,
    pub outside_systems: String,
    pub sequence: u64,
    pub issued_at: String,
    pub not_after: String,
    pub evaluated_at: i64,
    pub alg: SealAlgorithm,
    pub referrer_key_id: String,
    pub revoked_count: usize,
    pub revoked_referral_ids: Vec<String>,
    pub preimage_version: String,
    pub signed_sha256: String,
    pub unsigned_fields: Vec<String>,
    pub cryptographic_signature_verified: bool,
    pub signer_pinned: bool,
    pub pq_seal_feature_enabled: bool,
    pub access_granted: bool,
    pub identity_established: bool,
    pub authority_transferred: bool,
    pub recalls_existing_copies: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RevocationIssueError {
    KeyAlgorithmNotAllowed,
    InvalidDraft,
    Signing(IssueError),
    Revocation(RevocationError),
}

impl RevocationIssueError {
    pub const fn code(self) -> &'static str {
        match self {
            Self::KeyAlgorithmNotAllowed => "referral_key_algorithm_not_allowed",
            Self::InvalidDraft => "invalid_revocation_draft",
            Self::Signing(error) => error.code(),
            Self::Revocation(error) => error.code(),
        }
    }
}

impl fmt::Display for RevocationIssueError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.code())
    }
}

impl std::error::Error for RevocationIssueError {}

#[derive(Clone, Copy, Debug, Default)]
pub struct SignRevocationOptions {
    pub now: i64,
    pub randomness: MlDsaRandomness,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SignedRevocationList {
    pub file: String,
    pub report: RevocationReport,
}

#[inline]
fn validator() -> &'static jsonschema::Validator {
    static VALIDATOR: OnceLock<jsonschema::Validator> = OnceLock::new();
    VALIDATOR.get_or_init(|| {
        let schema: Value = serde_json::from_str(SCHEMA).expect("bundled revocation schema parses");
        jsonschema::options()
            .should_validate_formats(true)
            .build(&schema)
            .expect("bundled revocation schema compiles")
    })
}

fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn parse_time(text: &str) -> Result<i64, RevocationError> {
    timestamp::parse_utc_seconds(text).ok_or(RevocationError::InvalidTimestamp)
}

fn parse_json(input: &str) -> Result<Value, RevocationError> {
    json::parse(input).map_err(|_| {
        if serde_json::from_str::<Value>(input).is_ok() {
            RevocationError::DuplicateMember
        } else {
            RevocationError::InvalidJson
        }
    })
}

/// Fixed-order LF-terminated ASCII preimage covered by `signature_b64`.
/// Optional per-entry `reason` fields are intentionally excluded as unsigned display metadata.
pub fn build_revocation_preimage(list: &ReferralRevocationList) -> String {
    let mut out = String::from(REVOCATION_PREIMAGE_V1);
    out.push('\n');
    for line in [
        list.content_trust.as_str(),
        list.outside_systems.as_str(),
        &list.sequence.to_string(),
        list.issued_at.as_str(),
        list.not_after.as_str(),
        list.alg.as_str(),
        list.referrer_key_id.as_str(),
        &list.revoked.len().to_string(),
    ] {
        out.push_str(line);
        out.push('\n');
    }
    for entry in &list.revoked {
        out.push_str(&entry.referral_id);
        out.push('\n');
        out.push_str(&entry.revoked_at);
        out.push('\n');
    }
    out
}

/// Parse and structurally validate a referral revocation list (size, unique JSON keys, schema,
/// unique revoked referral ids, valid UTC timestamps, and bounded validity window).
pub fn parse_referral_revocation_list(
    input: &str,
) -> Result<ReferralRevocationList, RevocationError> {
    if input.len() > MAX_REVOCATION_BYTES {
        return Err(RevocationError::TooLarge);
    }
    let value = parse_json(input)?;
    if let Some(alg) = value.get("alg").and_then(Value::as_str)
        && !["ed25519", "ml-dsa-65", "ed25519+ml-dsa-65"].contains(&alg)
    {
        return Err(RevocationError::UnknownAlgorithm);
    }
    if !validator().is_valid(&value) {
        return Err(RevocationError::InvalidSchema);
    }
    let list: ReferralRevocationList =
        serde_json::from_value(value).map_err(|_| RevocationError::InvalidSchema)?;
    if list.revoked.is_empty() || list.revoked.len() > MAX_REVOKED_ENTRIES {
        return Err(RevocationError::InvalidSchema);
    }
    let issued_at = parse_time(&list.issued_at)?;
    let not_after = parse_time(&list.not_after)?;
    if issued_at >= not_after {
        return Err(RevocationError::InvalidValidityWindow);
    }
    if not_after - issued_at > MAX_REFERRAL_VALIDITY_SECONDS {
        return Err(RevocationError::ValidityWindowTooLong);
    }
    let mut seen = HashSet::with_capacity(list.revoked.len());
    for entry in &list.revoked {
        parse_time(&entry.revoked_at)?;
        if !seen.insert(entry.referral_id.as_str()) {
            return Err(RevocationError::DuplicateEntry);
        }
    }
    Ok(list)
}

fn verify_signature<V: SealVerifier + ?Sized>(
    list: &ReferralRevocationList,
    preimage: &str,
    verifier: &V,
) -> Result<(), SealError> {
    let pubkey = decode_base64_canonical(&list.referrer_pubkey_b64)?;
    if pubkey.len() != list.alg.pubkey_len() {
        return Err(SealError::InvalidPubkeyLength);
    }
    let signature = decode_base64_canonical(&list.signature_b64)?;
    if signature.len() != list.alg.signature_len() {
        return Err(SealError::InvalidSignatureLength);
    }
    if compute_key_id(list.alg, &pubkey) != list.referrer_key_id {
        return Err(SealError::KeyIdMismatch);
    }
    verifier.verify(list.alg, &pubkey, preimage.as_bytes(), &signature)
}

/// Verify a signed referral revocation list against caller-pinned referrer keys and clock.
pub fn verify_referral_revocation<V: SealVerifier + ?Sized>(
    input: &str,
    options: &RevocationOptions<'_>,
    verifier: &V,
) -> Result<RevocationReport, RevocationError> {
    if options.trusted_key_ids.is_empty() || options.trusted_key_ids.len() > MAX_TRUSTED_KEY_IDS {
        return Err(RevocationError::PinRequired);
    }
    let list = parse_referral_revocation_list(input)?;
    let preimage = build_revocation_preimage(&list);
    verify_signature(&list, &preimage, verifier).map_err(RevocationError::Signature)?;
    if !options.trusted_key_ids.contains(&list.referrer_key_id) {
        return Err(RevocationError::UntrustedReferrer);
    }
    let issued_at = parse_time(&list.issued_at)?;
    let not_after = parse_time(&list.not_after)?;
    if options.now < issued_at - REFERRAL_FUTURE_SKEW_SECONDS {
        return Err(RevocationError::NotYetValid);
    }
    if options.now > not_after {
        return Err(RevocationError::Expired);
    }
    let unsigned_fields = if list.revoked.iter().any(|entry| entry.reason.is_some()) {
        vec!["revoked[].reason".to_owned()]
    } else {
        Vec::new()
    };
    Ok(RevocationReport {
        valid: true,
        revocation_version: list.revocation_version,
        content_trust: list.content_trust,
        outside_systems: list.outside_systems,
        sequence: list.sequence,
        issued_at: list.issued_at,
        not_after: list.not_after,
        evaluated_at: options.now,
        alg: list.alg,
        referrer_key_id: list.referrer_key_id,
        revoked_count: list.revoked.len(),
        revoked_referral_ids: list.revoked.into_iter().map(|e| e.referral_id).collect(),
        preimage_version: REVOCATION_PREIMAGE_V1.to_owned(),
        signed_sha256: sha256_hex(preimage.as_bytes()),
        unsigned_fields,
        cryptographic_signature_verified: true,
        signer_pinned: true,
        pq_seal_feature_enabled: PQ_SEAL_ENABLED,
        access_granted: false,
        identity_established: false,
        authority_transferred: false,
        recalls_existing_copies: false,
    })
}

/// Verify a signed referral revocation list against caller-pinned referrer keys, clock,
/// and an optional previously accepted revocation list to prevent stale-CRL sequence rollback.
pub fn verify_referral_revocation_with_previous<V: SealVerifier + ?Sized>(
    input: &str,
    previous: Option<&str>,
    options: &RevocationOptions<'_>,
    verifier: &V,
) -> Result<RevocationReport, RevocationError> {
    let report = verify_referral_revocation(input, options, verifier)?;
    if let Some(prev_input) = previous {
        let prev = parse_referral_revocation_list(prev_input)
            .map_err(|_| RevocationError::InvalidPrevious)?;
        let prev_preimage = build_revocation_preimage(&prev);
        verify_signature(&prev, &prev_preimage, verifier)
            .map_err(|_| RevocationError::InvalidPrevious)?;
        if !options.trusted_key_ids.contains(&prev.referrer_key_id) {
            return Err(RevocationError::InvalidPrevious);
        }
        // Sequence numbers belong to one referrer. A higher sequence from another
        // pinned referrer is not a successor of this list, and treating it as one
        // would drop the earlier referrer's revocations.
        if prev.referrer_key_id != report.referrer_key_id {
            return Err(RevocationError::InvalidPrevious);
        }
        if report.sequence < prev.sequence {
            return Err(RevocationError::Rollback);
        }
        if report.sequence == prev.sequence
            && report.signed_sha256 != sha256_hex(prev_preimage.as_bytes())
        {
            return Err(RevocationError::SequenceReused);
        }
    }
    Ok(report)
}

/// [`verify_referral_revocation`] with this library's own signature verifiers.
pub fn verify_referral_revocation_with_default_verifier(
    input: &str,
    options: &RevocationOptions<'_>,
) -> Result<RevocationReport, RevocationError> {
    verify_referral_revocation(input, options, &DefaultSealVerifier)
}

/// Sign a referral revocation draft with `key` and self-verify before returning.
pub fn sign_referral_revocation(
    draft: &str,
    key: &SealKey,
    options: &SignRevocationOptions,
) -> Result<SignedRevocationList, RevocationIssueError> {
    let refused = RevocationIssueError::Revocation;
    if !referral_algorithm_allowed(key.alg()) {
        return Err(RevocationIssueError::KeyAlgorithmNotAllowed);
    }
    if draft.len() > MAX_REVOCATION_BYTES {
        return Err(refused(RevocationError::TooLarge));
    }
    let value = parse_json(draft).map_err(refused)?;
    let draft: RevocationDraft =
        serde_json::from_value(value).map_err(|_| RevocationIssueError::InvalidDraft)?;
    let mut list = ReferralRevocationList {
        revocation_version: draft.revocation_version,
        content_trust: draft.content_trust,
        outside_systems: draft.outside_systems,
        sequence: draft.sequence,
        issued_at: draft.issued_at,
        not_after: draft.not_after,
        revoked: draft.revoked,
        alg: key.alg(),
        referrer_key_id: key.key_id().to_owned(),
        referrer_pubkey_b64: encode_base64(key.pubkey()),
        signature_b64: String::new(),
    };
    let signature = key
        .sign(
            build_revocation_preimage(&list).as_bytes(),
            options.randomness,
        )
        .map_err(RevocationIssueError::Signing)?;
    list.signature_b64 = encode_base64(&signature);
    let mut file =
        serde_json::to_string_pretty(&list).map_err(|_| refused(RevocationError::InvalidSchema))?;
    file.push('\n');
    let trusted = [list.referrer_key_id];
    let report = verify_referral_revocation(
        &file,
        &RevocationOptions {
            now: options.now,
            trusted_key_ids: &trusted,
        },
        &DefaultSealVerifier,
    )
    .map_err(refused)?;
    Ok(SignedRevocationList { file, report })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const CREATED: &str = "2026-12-01T00:00:00Z";
    const NOW: i64 = 1_796_169_600; // 2026-12-02T00:00:00Z
    const REF_ID: &str = "11111111-2222-4333-8444-555555555555";

    fn test_key(alg: SealAlgorithm, label: &str) -> SealKey {
        let seed: [u8; 32] = Sha256::digest(label.as_bytes()).into();
        let private = match alg {
            SealAlgorithm::Ed25519MlDsa65 => [seed, seed].concat(),
            _ => seed.to_vec(),
        };
        SealKey::from_private_key(alg, &private, CREATED).expect("test key")
    }

    fn draft(reason: Option<&str>) -> String {
        let mut entry = json!({
            "referral_id": REF_ID,
            "revoked_at": "2026-12-01T12:00:00Z"
        });
        if let Some(reason) = reason {
            entry["reason"] = json!(reason);
        }
        json!({
            "revocation_version": REVOCATION_VERSION,
            "content_trust": "untrusted_peer_referral_revocation",
            "outside_systems": "not_granted",
            "sequence": 1,
            "issued_at": "2026-12-01T12:00:00Z",
            "not_after": "2026-12-15T12:00:00Z",
            "revoked": [entry]
        })
        .to_string()
    }

    #[test]
    fn sign_and_verify_round_trip_and_reject_tampering_and_expiry() {
        let mut algs = vec![SealAlgorithm::Ed25519];
        if PQ_SEAL_ENABLED {
            algs.extend([SealAlgorithm::MlDsa65, SealAlgorithm::Ed25519MlDsa65]);
        }
        for alg in algs {
            let key = test_key(alg, "rev-referrer");
            let other = test_key(SealAlgorithm::Ed25519, "rev-other");
            let issued = sign_referral_revocation(
                &draft(Some("room migrated")),
                &key,
                &SignRevocationOptions {
                    now: NOW,
                    randomness: MlDsaRandomness::ZeroForTestVectors,
                },
            )
            .expect("sign revocation");
            assert!(issued.report.valid);
            assert_eq!(issued.report.revoked_referral_ids, vec![REF_ID]);
            assert_eq!(issued.report.unsigned_fields, vec!["revoked[].reason"]);
            assert!(!issued.report.recalls_existing_copies);

            let trusted = [key.key_id().to_owned()];
            // Reason is unsigned display metadata: changing it keeps signature valid.
            let modified_reason = issued.file.replace("room migrated", "relayed note");
            assert!(
                verify_referral_revocation_with_default_verifier(
                    &modified_reason,
                    &RevocationOptions {
                        now: NOW,
                        trusted_key_ids: &trusted,
                    }
                )
                .is_ok()
            );

            // Tampering with signed referral_id fails cryptographic verification.
            let tampered_id = issued
                .file
                .replace(REF_ID, "11111111-2222-4333-8444-555555555556");
            assert_eq!(
                verify_referral_revocation_with_default_verifier(
                    &tampered_id,
                    &RevocationOptions {
                        now: NOW,
                        trusted_key_ids: &trusted,
                    }
                ),
                Err(RevocationError::Signature(
                    SealError::CryptographicVerificationFailed
                ))
            );

            // Wrong pin fails UntrustedReferrer.
            let wrong_pin = [other.key_id().to_owned()];
            assert_eq!(
                verify_referral_revocation_with_default_verifier(
                    &issued.file,
                    &RevocationOptions {
                        now: NOW,
                        trusted_key_ids: &wrong_pin,
                    }
                ),
                Err(RevocationError::UntrustedReferrer)
            );

            // Past not_after fails Expired; before issued_at - skew fails NotYetValid.
            assert_eq!(
                verify_referral_revocation_with_default_verifier(
                    &issued.file,
                    &RevocationOptions {
                        now: NOW + 30 * 86_400,
                        trusted_key_ids: &trusted,
                    }
                ),
                Err(RevocationError::Expired)
            );
            assert_eq!(
                verify_referral_revocation_with_default_verifier(
                    &issued.file,
                    &RevocationOptions {
                        now: 1_796_083_200,
                        trusted_key_ids: &trusted,
                    }
                ),
                Err(RevocationError::NotYetValid)
            );
        }
    }

    #[test]
    fn rejects_duplicate_entries_bad_windows_and_oversized_or_duplicate_json() {
        let key = test_key(SealAlgorithm::Ed25519, "rev-bad");
        let opts = SignRevocationOptions {
            now: NOW,
            randomness: MlDsaRandomness::ZeroForTestVectors,
        };
        let dup_draft = json!({
            "revocation_version": REVOCATION_VERSION,
            "content_trust": "untrusted_peer_referral_revocation",
            "outside_systems": "not_granted",
            "sequence": 1,
            "issued_at": "2026-12-01T12:00:00Z",
            "not_after": "2026-12-15T12:00:00Z",
            "revoked": [
                {"referral_id": REF_ID, "revoked_at": "2026-12-01T12:00:00Z"},
                {"referral_id": REF_ID, "revoked_at": "2026-12-01T12:05:00Z"}
            ]
        })
        .to_string();
        assert_eq!(
            sign_referral_revocation(&dup_draft, &key, &opts),
            Err(RevocationIssueError::Revocation(
                RevocationError::DuplicateEntry
            ))
        );
        let too_long = draft(None).replace("2026-12-15T12:00:00Z", "2027-02-01T12:00:00Z");
        assert_eq!(
            sign_referral_revocation(&too_long, &key, &opts),
            Err(RevocationIssueError::Revocation(
                RevocationError::ValidityWindowTooLong
            ))
        );
        let reversed = draft(None).replace("2026-12-15T12:00:00Z", "2026-12-01T12:00:00Z");
        assert_eq!(
            sign_referral_revocation(&reversed, &key, &opts),
            Err(RevocationIssueError::Revocation(
                RevocationError::InvalidValidityWindow
            ))
        );
        let oversized = " ".repeat(MAX_REVOCATION_BYTES + 1);
        assert_eq!(
            parse_referral_revocation_list(&oversized),
            Err(RevocationError::TooLarge)
        );
        assert_eq!(
            parse_referral_revocation_list(r#"{"sequence":1,"sequence":2}"#),
            Err(RevocationError::DuplicateMember)
        );
        assert_eq!(
            parse_referral_revocation_list(r#"{"alg":"rsa-pss"}"#),
            Err(RevocationError::UnknownAlgorithm)
        );
        assert_eq!(
            verify_referral_revocation_with_default_verifier(
                "{}",
                &RevocationOptions {
                    now: NOW,
                    trusted_key_ids: &[],
                }
            ),
            Err(RevocationError::PinRequired)
        );
    }

    #[test]
    fn verify_with_previous_enforces_monotonic_sequence_and_rejects_rollback_or_reuse() {
        let key = test_key(SealAlgorithm::Ed25519, "rev-monotonic");
        let other = test_key(SealAlgorithm::Ed25519, "rev-untrusted");
        let sign_opts = SignRevocationOptions {
            now: NOW,
            randomness: MlDsaRandomness::ZeroForTestVectors,
        };
        let list_seq1 = sign_referral_revocation(&draft(None), &key, &sign_opts).expect("seq1");
        let seq1_alt_draft = draft(None).replace(REF_ID, "22222222-3333-4444-8555-666666666666");
        let list_seq1_alt =
            sign_referral_revocation(&seq1_alt_draft, &key, &sign_opts).expect("seq1 alt");
        let seq2_draft = draft(None).replace("\"sequence\":1", "\"sequence\":2");
        let list_seq2 = sign_referral_revocation(&seq2_draft, &key, &sign_opts).expect("seq2");
        let other_seq1 = sign_referral_revocation(&draft(None), &other, &sign_opts).expect("other");

        let trusted = [key.key_id().to_owned()];
        let opts = RevocationOptions {
            now: NOW,
            trusted_key_ids: &trusted,
        };

        // No previous list, identical sequence, and strictly higher sequence all pass.
        assert!(
            verify_referral_revocation_with_previous(
                &list_seq1.file,
                None,
                &opts,
                &DefaultSealVerifier
            )
            .is_ok()
        );
        assert!(
            verify_referral_revocation_with_previous(
                &list_seq1.file,
                Some(&list_seq1.file),
                &opts,
                &DefaultSealVerifier
            )
            .is_ok()
        );
        let advanced = verify_referral_revocation_with_previous(
            &list_seq2.file,
            Some(&list_seq1.file),
            &opts,
            &DefaultSealVerifier,
        )
        .expect("seq2 advances seq1");
        assert_eq!(advanced.sequence, 2);

        // Stale rollback (seq 1 after seq 2) is refused.
        assert_eq!(
            verify_referral_revocation_with_previous(
                &list_seq1.file,
                Some(&list_seq2.file),
                &opts,
                &DefaultSealVerifier
            ),
            Err(RevocationError::Rollback)
        );
        assert_eq!(RevocationError::Rollback.code(), "revocation_list_rollback");

        // Same sequence with different signed content is equivocation (SequenceReused).
        assert_eq!(
            verify_referral_revocation_with_previous(
                &list_seq1_alt.file,
                Some(&list_seq1.file),
                &opts,
                &DefaultSealVerifier
            ),
            Err(RevocationError::SequenceReused)
        );
        assert_eq!(
            RevocationError::SequenceReused.code(),
            "revocation_sequence_reused"
        );

        // Malformed or untrusted previous list is refused.
        for bad_prev in ["not json", other_seq1.file.as_str()] {
            assert_eq!(
                verify_referral_revocation_with_previous(
                    &list_seq2.file,
                    Some(bad_prev),
                    &opts,
                    &DefaultSealVerifier
                ),
                Err(RevocationError::InvalidPrevious)
            );
        }
        assert_eq!(
            RevocationError::InvalidPrevious.code(),
            "invalid_previous_revocation_list"
        );
    }

    #[test]
    fn verify_with_previous_refuses_a_different_pinned_referrer() {
        let alice = test_key(SealAlgorithm::Ed25519, "rev-alice");
        let bob = test_key(SealAlgorithm::Ed25519, "rev-bob");
        let sign_opts = SignRevocationOptions {
            now: NOW,
            randomness: MlDsaRandomness::ZeroForTestVectors,
        };
        let alice_seq5 = draft(None).replace("\"sequence\":1", "\"sequence\":5");
        let bob_seq6 = draft(None)
            .replace("\"sequence\":1", "\"sequence\":6")
            .replace(REF_ID, "22222222-3333-4444-8555-666666666666");
        let alice_list = sign_referral_revocation(&alice_seq5, &alice, &sign_opts).expect("alice");
        let bob_list = sign_referral_revocation(&bob_seq6, &bob, &sign_opts).expect("bob");
        let trusted = [alice.key_id().to_owned(), bob.key_id().to_owned()];
        let opts = RevocationOptions {
            now: NOW,
            trusted_key_ids: &trusted,
        };
        assert_eq!(
            verify_referral_revocation_with_previous(
                &bob_list.file,
                Some(&alice_list.file),
                &opts,
                &DefaultSealVerifier
            ),
            Err(RevocationError::InvalidPrevious)
        );
        let alice_seq6 = draft(None).replace("\"sequence\":1", "\"sequence\":6");
        let alice_later =
            sign_referral_revocation(&alice_seq6, &alice, &sign_opts).expect("alice later");
        let advanced = verify_referral_revocation_with_previous(
            &alice_later.file,
            Some(&alice_list.file),
            &opts,
            &DefaultSealVerifier,
        )
        .expect("same referrer advances");
        assert_eq!(advanced.referrer_key_id, alice.key_id());
        assert_eq!(advanced.sequence, 6);
    }
}
