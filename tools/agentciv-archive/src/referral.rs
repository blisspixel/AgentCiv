//! Offline issuing and verification of one signed peer referral
//! (`agentciv-peer-referral/0.1-draft`).
//!
//! `docs/DISCOVERY_AND_REFERRALS.md` and `schemas/peer-referral.schema.json` are the contract;
//! this module is one reader and one writer of it. A referral is one key holder's signed claim
//! about where a room is. A verified referral shows only that the holder of a key the caller
//! already pinned signed those exact fields, that the referral is addressed to the caller when
//! it names an audience, that it has not expired, and, when the caller keeps a ledger, that the
//! caller has not accepted it before. It does not show that the room exists, agreed to be named,
//! is safe, or deserves trust. It grants no access, establishes no identity, and transfers no
//! authority. Nothing here fetches a URL or contacts the named room.

use crate::issue::{IssueError, MlDsaRandomness, SealKey};
use crate::seal::{
    SealAlgorithm, SealError, SealVerifier, compute_key_id, decode_base64_canonical, encode_base64,
};
use crate::seal_crypto::{DefaultSealVerifier, PQ_SEAL_ENABLED};
use crate::{json, timestamp};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::fmt;
use std::sync::OnceLock;

pub const REFERRAL_VERSION: &str = "agentciv-peer-referral/0.1-draft";
/// First preimage line of a referral without an `audience`.
pub const REFERRAL_PREIMAGE_V1: &str = "agentciv-peer-referral-v1";
/// First preimage line of a referral that names an `audience`.
pub const REFERRAL_PREIMAGE_V2: &str = "agentciv-peer-referral-v2";
/// Largest accepted referral document, in bytes, including insignificant whitespace.
pub const MAX_REFERRAL_BYTES: usize = 32 * 1024;
/// Longest accepted `expires_at - issued_at`: 30 days.
pub const MAX_REFERRAL_VALIDITY_SECONDS: i64 = 30 * 86_400;
/// How far `issued_at` may lie ahead of the verifier's clock.
pub const REFERRAL_FUTURE_SKEW_SECONDS: i64 = 300;
/// Most pinned key ids a caller may supply.
pub const MAX_TRUSTED_KEY_IDS: usize = 16;
/// Most names a caller may say it answers to.
pub const MAX_AUDIENCES: usize = 8;
pub const SEEN_LEDGER_VERSION: &str = "agentciv-referral-seen/0.1-draft";
/// Largest accepted seen ledger, in bytes.
pub const MAX_SEEN_LEDGER_BYTES: usize = 1024 * 1024;
/// Most unexpired referrals one seen ledger holds.
pub const MAX_SEEN_ENTRIES: usize = 2048;

const SCHEMA: &str = include_str!("../../../schemas/peer-referral.schema.json");
const UNSIGNED_FIELDS: [&str; 3] = ["summary", "steward_note", "copying_terms"];

/// A refusal to accept a referral. Codes are stable snake_case strings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReferralError {
    TooLarge,
    InvalidJson,
    DuplicateMember,
    UnknownAlgorithm,
    InvalidSchema,
    InvalidTimestamp,
    InvalidValidityWindow,
    ValidityWindowTooLong,
    /// A key, signature, or key id that does not decode, bind, or verify.
    Signature(SealError),
    PinRequired,
    UntrustedReferrer,
    AudienceMismatch,
    AudienceMissing,
    NotYetValid,
    Expired,
    InvalidRevocationList,
    RevocationListExpired,
    RevocationSignerMismatch,
    Revoked,
    InvalidSeenLedger,
    SeenLedgerFull,
    Replayed,
    IdReused,
}

impl ReferralError {
    pub const fn code(self) -> &'static str {
        match self {
            Self::TooLarge => "referral_too_large",
            Self::InvalidJson => "invalid_json",
            Self::DuplicateMember => "referral_duplicate_member",
            Self::UnknownAlgorithm => "referral_unknown_algorithm",
            Self::InvalidSchema => "invalid_referral_schema",
            Self::InvalidTimestamp => "invalid_timestamp",
            Self::InvalidValidityWindow => "invalid_validity_window",
            Self::ValidityWindowTooLong => "validity_window_too_long",
            Self::Signature(error) => error.code(),
            Self::PinRequired => "referral_pin_required",
            Self::UntrustedReferrer => "untrusted_referrer",
            Self::AudienceMismatch => "referral_audience_mismatch",
            Self::AudienceMissing => "referral_audience_missing",
            Self::NotYetValid => "not_yet_valid",
            Self::Expired => "expired",
            Self::InvalidRevocationList => "invalid_revocation_list",
            Self::RevocationListExpired => "revocation_list_expired",
            Self::RevocationSignerMismatch => "revocation_signer_mismatch",
            Self::Revoked => "referral_revoked",
            Self::InvalidSeenLedger => "invalid_seen_ledger",
            Self::SeenLedgerFull => "seen_ledger_full",
            Self::Replayed => "referral_replayed",
            Self::IdReused => "referral_id_reused",
        }
    }
}

impl fmt::Display for ReferralError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.code())
    }
}

impl std::error::Error for ReferralError {}

/// One signed referral, with members in the order the issuing command writes them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Referral {
    pub referral_version: String,
    pub referral_id: String,
    pub content_trust: String,
    pub outside_systems: String,
    pub world_id: String,
    pub profile: String,
    pub endpoint_url: String,
    pub retention_seconds: u64,
    pub issued_at: String,
    pub expires_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audience: Option<String>,
    pub alg: SealAlgorithm,
    pub referrer_key_id: String,
    pub referrer_pubkey_b64: String,
    pub signature_b64: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub steward_note: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub copying_terms: Option<String>,
}

/// A referral before signing: every member except the four the key supplies.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
struct ReferralDraft {
    referral_version: String,
    referral_id: String,
    content_trust: String,
    outside_systems: String,
    world_id: String,
    profile: String,
    endpoint_url: String,
    retention_seconds: u64,
    issued_at: String,
    expires_at: String,
    #[serde(default)]
    audience: Option<String>,
    #[serde(default)]
    summary: Option<String>,
    #[serde(default)]
    steward_note: Option<String>,
    #[serde(default)]
    copying_terms: Option<String>,
}

/// What a caller records after accepting a referral, so a later copy can be refused.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SeenEntry {
    pub referrer_key_id: String,
    pub referral_id: String,
    /// SHA-256 of the signed preimage, so the same id over different content is told apart.
    pub signed_sha256: String,
    pub expires_at: String,
}

/// A caller's own record of referrals it has accepted and that have not yet expired.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SeenLedger {
    pub ledger_version: String,
    pub entries: Vec<SeenEntry>,
}

/// Caller-supplied verification inputs. None of them is read from the referral itself.
#[derive(Clone, Copy, Debug, Default)]
pub struct ReferralOptions<'a> {
    /// Evaluation time in POSIX seconds.
    pub now: i64,
    /// Key ids the caller already pins. At least one is required: a referral carries its own
    /// public key, so without a pin a valid signature shows nothing about who signed.
    pub trusted_key_ids: &'a [String],
    /// Names the caller answers to. A referral that names an audience is refused unless its
    /// audience equals one of these byte for byte.
    pub audiences: &'a [String],
    /// Refuse a referral that names no audience.
    pub require_audience: bool,
    /// Exact text of the caller's seen ledger. When supplied, a referral already recorded
    /// there is refused.
    pub seen: Option<&'a str>,
    /// Exact text of a signed pre-expiry revocation list from the referrer. When supplied,
    /// the list must verify under the same pinned keys and clock and match the referral's
    /// `referrer_key_id`; a listed `referral_id` is refused with `referral_revoked`.
    pub revocations: Option<&'a str>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReferralReport {
    pub valid: bool,
    pub referral_version: String,
    pub referral_id: String,
    pub content_trust: String,
    pub outside_systems: String,
    pub world_id: String,
    pub profile: String,
    pub endpoint_url: String,
    pub retention_seconds: u64,
    pub issued_at: String,
    pub expires_at: String,
    pub evaluated_at: i64,
    pub alg: SealAlgorithm,
    pub referrer_key_id: String,
    pub audience: Option<String>,
    /// True when the referral names an audience and it matched one the caller supplied.
    pub audience_bound: bool,
    pub preimage_version: String,
    pub signed_sha256: String,
    /// Members present in the document that no signature covers. Treat them as display text
    /// anyone could have changed.
    pub unsigned_fields: Vec<String>,
    pub cryptographic_signature_verified: bool,
    pub signer_pinned: bool,
    /// True only when the caller supplied its seen ledger.
    pub replay_checked: bool,
    /// True only when the caller supplied a verified revocation list for this referrer.
    pub revocation_checked: bool,
    /// The entry to add to the caller's seen ledger.
    pub seen_entry: SeenEntry,
    pub pq_seal_feature_enabled: bool,
    pub verification_scope: String,
    pub referral_is_endorsement: bool,
    pub access_granted: bool,
    pub identity_established: bool,
    pub authority_transferred: bool,
    pub endpoint_contacted: bool,
}

#[inline]
fn validator() -> &'static jsonschema::Validator {
    static VALIDATOR: OnceLock<jsonschema::Validator> = OnceLock::new();
    VALIDATOR.get_or_init(|| {
        let schema: Value = serde_json::from_str(SCHEMA).expect("bundled referral schema parses");
        jsonschema::options()
            .should_validate_formats(true)
            .build(&schema)
            .expect("bundled referral schema compiles")
    })
}

fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn parse_time(text: &str) -> Result<i64, ReferralError> {
    timestamp::parse_utc_seconds(text).ok_or(ReferralError::InvalidTimestamp)
}

/// Whether a referral may be signed with `alg`. SLH-DSA seal keys are not referral keys.
pub const fn referral_algorithm_allowed(alg: SealAlgorithm) -> bool {
    matches!(
        alg,
        SealAlgorithm::Ed25519 | SealAlgorithm::MlDsa65 | SealAlgorithm::Ed25519MlDsa65
    )
}

/// Parse JSON, telling a repeated member name apart from other malformed input.
fn parse_json(input: &str) -> Result<Value, ReferralError> {
    json::parse(input).map_err(|_| {
        if serde_json::from_str::<Value>(input).is_ok() {
            ReferralError::DuplicateMember
        } else {
            ReferralError::InvalidJson
        }
    })
}

/// Parse a referral and apply every check that needs neither a clock nor a key: byte cap,
/// duplicate members, known algorithm, schema, timestamp syntax, and the validity window.
#[inline]
pub fn parse_referral(input: &str) -> Result<Referral, ReferralError> {
    if input.len() > MAX_REFERRAL_BYTES {
        return Err(ReferralError::TooLarge);
    }
    let value = parse_json(input)?;
    if let Some(alg) = value.get("alg").and_then(Value::as_str)
        && !["ed25519", "ml-dsa-65", "ed25519+ml-dsa-65"].contains(&alg)
    {
        return Err(ReferralError::UnknownAlgorithm);
    }
    if !validator().is_valid(&value) {
        return Err(ReferralError::InvalidSchema);
    }
    let referral: Referral =
        serde_json::from_value(value).map_err(|_| ReferralError::InvalidSchema)?;
    // The schema patterns already exclude line breaks. This guards the line preimage if a
    // pattern is ever loosened.
    if signed_lines(&referral)
        .iter()
        .any(|line| line.bytes().any(|byte| byte.is_ascii_control()))
    {
        return Err(ReferralError::InvalidSchema);
    }
    let issued_at = parse_time(&referral.issued_at)?;
    let expires_at = parse_time(&referral.expires_at)?;
    if issued_at >= expires_at {
        return Err(ReferralError::InvalidValidityWindow);
    }
    if expires_at - issued_at > MAX_REFERRAL_VALIDITY_SECONDS {
        return Err(ReferralError::ValidityWindowTooLong);
    }
    Ok(referral)
}

/// Every signed line after the version line, in order.
fn signed_lines(referral: &Referral) -> Vec<String> {
    let mut lines = vec![
        referral.referral_id.clone(),
        referral.content_trust.clone(),
        referral.outside_systems.clone(),
        referral.world_id.clone(),
        referral.profile.clone(),
        referral.endpoint_url.clone(),
        referral.retention_seconds.to_string(),
        referral.issued_at.clone(),
        referral.expires_at.clone(),
        referral.alg.as_str().to_owned(),
        referral.referrer_key_id.clone(),
    ];
    lines.extend(referral.audience.clone());
    lines
}

/// The preimage version line a referral is signed under: `-v2` exactly when it names an
/// audience, `-v1` otherwise.
pub const fn referral_preimage_version(referral: &Referral) -> &'static str {
    if referral.audience.is_some() {
        REFERRAL_PREIMAGE_V2
    } else {
        REFERRAL_PREIMAGE_V1
    }
}

/// The exact UTF-8 bytes the signature covers: LF-terminated lines in fixed order. Without an
/// audience this is the 12-line `agentciv-peer-referral-v1` preimage; with one it is the
/// 13-line `agentciv-peer-referral-v2` preimage, whose last line is the audience.
pub fn build_referral_preimage(referral: &Referral) -> String {
    let mut preimage = String::from(referral_preimage_version(referral));
    preimage.push('\n');
    for line in signed_lines(referral) {
        preimage.push_str(&line);
        preimage.push('\n');
    }
    preimage
}

fn verify_signature<V: SealVerifier + ?Sized>(
    referral: &Referral,
    preimage: &str,
    verifier: &V,
) -> Result<(), SealError> {
    let pubkey = decode_base64_canonical(&referral.referrer_pubkey_b64)?;
    if pubkey.len() != referral.alg.pubkey_len() {
        return Err(SealError::InvalidPubkeyLength);
    }
    let signature = decode_base64_canonical(&referral.signature_b64)?;
    if signature.len() != referral.alg.signature_len() {
        return Err(SealError::InvalidSignatureLength);
    }
    if compute_key_id(referral.alg, &pubkey) != referral.referrer_key_id {
        return Err(SealError::KeyIdMismatch);
    }
    verifier.verify(referral.alg, &pubkey, preimage.as_bytes(), &signature)
}

/// Parse a seen ledger and check its bounds and field shapes.
pub fn parse_seen_ledger(input: &str) -> Result<SeenLedger, ReferralError> {
    let invalid = ReferralError::InvalidSeenLedger;
    if input.len() > MAX_SEEN_LEDGER_BYTES {
        return Err(invalid);
    }
    let value = json::parse(input).map_err(|_| invalid)?;
    let ledger: SeenLedger = serde_json::from_value(value).map_err(|_| invalid)?;
    let is_hex = |text: &str| {
        text.len() == 64
            && text
                .bytes()
                .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
    };
    let well_formed = |entry: &SeenEntry| {
        is_hex(&entry.referrer_key_id)
            && is_hex(&entry.signed_sha256)
            && entry.referral_id.len() == 36
            && entry
                .referral_id
                .bytes()
                .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f' | b'-'))
            && timestamp::parse_utc_seconds(&entry.expires_at).is_some()
    };
    if ledger.ledger_version != SEEN_LEDGER_VERSION
        || ledger.entries.len() > MAX_SEEN_ENTRIES
        || !ledger.entries.iter().all(well_formed)
    {
        return Err(invalid);
    }
    Ok(ledger)
}

/// Return the caller's next seen ledger: the earlier one without entries that have expired at
/// `now`, plus `entry`. The earlier ledger is not changed. A ledger already holding
/// [`MAX_SEEN_ENTRIES`] unexpired entries is refused instead of forgetting one, because a
/// forgotten entry could be replayed.
pub fn record_seen(
    ledger: Option<&str>,
    entry: &SeenEntry,
    now: i64,
) -> Result<String, ReferralError> {
    let mut ledger = match ledger {
        Some(text) => parse_seen_ledger(text)?,
        None => SeenLedger {
            ledger_version: SEEN_LEDGER_VERSION.to_owned(),
            entries: Vec::new(),
        },
    };
    ledger.entries.retain(|kept| {
        timestamp::parse_utc_seconds(&kept.expires_at).is_some_and(|expires| expires > now)
            && kept != entry
    });
    if ledger.entries.len() >= MAX_SEEN_ENTRIES {
        return Err(ReferralError::SeenLedgerFull);
    }
    ledger.entries.push(entry.clone());
    let mut text =
        serde_json::to_string_pretty(&ledger).map_err(|_| ReferralError::InvalidSeenLedger)?;
    text.push('\n');
    Ok(text)
}

/// [`verify_referral`] with this library's own signature verifiers.
pub fn verify_referral_with_default_verifier(
    input: &str,
    options: &ReferralOptions<'_>,
) -> Result<ReferralReport, ReferralError> {
    verify_referral(input, options, &DefaultSealVerifier)
}

/// Verify one referral in the order `docs/DISCOVERY_AND_REFERRALS.md` section 8 fixes:
/// structure, signature, pin, audience, freshness, then reuse against the caller's ledger.
pub fn verify_referral<V: SealVerifier + ?Sized>(
    input: &str,
    options: &ReferralOptions<'_>,
    verifier: &V,
) -> Result<ReferralReport, ReferralError> {
    if options.trusted_key_ids.is_empty() {
        return Err(ReferralError::PinRequired);
    }
    let referral = parse_referral(input)?;
    let preimage = build_referral_preimage(&referral);
    verify_signature(&referral, &preimage, verifier).map_err(ReferralError::Signature)?;
    if !options.trusted_key_ids.contains(&referral.referrer_key_id) {
        return Err(ReferralError::UntrustedReferrer);
    }
    match &referral.audience {
        Some(audience) if !options.audiences.iter().any(|name| name == audience) => {
            return Err(ReferralError::AudienceMismatch);
        }
        None if options.require_audience => return Err(ReferralError::AudienceMissing),
        _ => {}
    }
    let issued_at = parse_time(&referral.issued_at)?;
    let expires_at = parse_time(&referral.expires_at)?;
    if options.now < issued_at - REFERRAL_FUTURE_SKEW_SECONDS {
        return Err(ReferralError::NotYetValid);
    }
    if options.now >= expires_at {
        return Err(ReferralError::Expired);
    }
    if let Some(revocations) = options.revocations {
        let rev_report = crate::referral_revocation::verify_referral_revocation(
            revocations,
            &crate::referral_revocation::RevocationOptions {
                now: options.now,
                trusted_key_ids: options.trusted_key_ids,
            },
            verifier,
        )
        .map_err(|error| match error {
            crate::referral_revocation::RevocationError::Expired => {
                ReferralError::RevocationListExpired
            }
            crate::referral_revocation::RevocationError::UntrustedReferrer => {
                ReferralError::RevocationSignerMismatch
            }
            _ => ReferralError::InvalidRevocationList,
        })?;
        if rev_report.referrer_key_id != referral.referrer_key_id {
            return Err(ReferralError::RevocationSignerMismatch);
        }
        if rev_report
            .revoked_referral_ids
            .iter()
            .any(|id| id == &referral.referral_id)
        {
            return Err(ReferralError::Revoked);
        }
    }
    let seen_entry = SeenEntry {
        referrer_key_id: referral.referrer_key_id.clone(),
        referral_id: referral.referral_id.clone(),
        signed_sha256: sha256_hex(preimage.as_bytes()),
        expires_at: referral.expires_at.clone(),
    };
    if let Some(seen) = options.seen {
        for earlier in parse_seen_ledger(seen)?.entries {
            if earlier.referrer_key_id == seen_entry.referrer_key_id
                && earlier.referral_id == seen_entry.referral_id
            {
                return Err(if earlier.signed_sha256 == seen_entry.signed_sha256 {
                    ReferralError::Replayed
                } else {
                    ReferralError::IdReused
                });
            }
        }
    }
    let present = [
        &referral.summary,
        &referral.steward_note,
        &referral.copying_terms,
    ];
    Ok(ReferralReport {
        valid: true,
        referral_version: referral.referral_version.clone(),
        referral_id: referral.referral_id.clone(),
        content_trust: referral.content_trust.clone(),
        outside_systems: referral.outside_systems.clone(),
        world_id: referral.world_id.clone(),
        profile: referral.profile.clone(),
        endpoint_url: referral.endpoint_url.clone(),
        retention_seconds: referral.retention_seconds,
        issued_at: referral.issued_at.clone(),
        expires_at: referral.expires_at.clone(),
        evaluated_at: options.now,
        alg: referral.alg,
        referrer_key_id: referral.referrer_key_id.clone(),
        audience_bound: referral.audience.is_some(),
        audience: referral.audience.clone(),
        preimage_version: referral_preimage_version(&referral).to_owned(),
        signed_sha256: seen_entry.signed_sha256.clone(),
        unsigned_fields: UNSIGNED_FIELDS
            .iter()
            .zip(present)
            .filter(|(_, value)| value.is_some())
            .map(|(name, _)| (*name).to_owned())
            .collect(),
        cryptographic_signature_verified: true,
        signer_pinned: true,
        replay_checked: options.seen.is_some(),
        revocation_checked: options.revocations.is_some(),
        seen_entry,
        pq_seal_feature_enabled: PQ_SEAL_ENABLED,
        verification_scope: "signature_pin_audience_expiry_and_reuse".to_owned(),
        referral_is_endorsement: false,
        access_granted: false,
        identity_established: false,
        authority_transferred: false,
        endpoint_contacted: false,
    })
}

/// A failure to issue a signed referral. Codes are stable snake_case strings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReferralIssueError {
    /// The key's algorithm is not one a referral may carry.
    KeyAlgorithmNotAllowed,
    /// The draft is not a referral without its four key-supplied members.
    InvalidDraft,
    /// The key could not sign (for example, no randomness for hedged ML-DSA).
    Signing(IssueError),
    /// The draft, or the signed result, failed the referral verifier with this code.
    Referral(ReferralError),
}

impl ReferralIssueError {
    pub const fn code(self) -> &'static str {
        match self {
            Self::KeyAlgorithmNotAllowed => "referral_key_algorithm_not_allowed",
            Self::InvalidDraft => "invalid_referral_draft",
            Self::Signing(error) => error.code(),
            Self::Referral(error) => error.code(),
        }
    }
}

impl fmt::Display for ReferralIssueError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.code())
    }
}

impl std::error::Error for ReferralIssueError {}

/// Caller-supplied issuing inputs.
#[derive(Clone, Copy, Debug, Default)]
pub struct SignReferralOptions {
    /// Evaluation time in POSIX seconds. A draft that has expired, or is issued more than the
    /// contract's skew ahead of this time, is refused.
    pub now: i64,
    /// ML-DSA-65 randomness. Leave as the default (`Hedged`) for real referrals.
    pub randomness: MlDsaRandomness,
}

/// What was issued. `file` holds the exact bytes to write; `report` holds public values only.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SignedReferral {
    pub file: String,
    pub report: ReferralReport,
}

/// Sign `draft` with `key` and return the referral only if it passes the verifier.
///
/// `draft` is a referral JSON object without `alg`, `referrer_key_id`, `referrer_pubkey_b64`,
/// and `signature_b64`; the key supplies those. Every other member is signed or carried exactly
/// as written: nothing is filled in, renumbered, or re-dated. The signature is computed in
/// memory before the full check and is discarded when that check fails.
pub fn sign_referral(
    draft: &str,
    key: &SealKey,
    options: &SignReferralOptions,
) -> Result<SignedReferral, ReferralIssueError> {
    let refused = ReferralIssueError::Referral;
    if !referral_algorithm_allowed(key.alg()) {
        return Err(ReferralIssueError::KeyAlgorithmNotAllowed);
    }
    if draft.len() > MAX_REFERRAL_BYTES {
        return Err(refused(ReferralError::TooLarge));
    }
    let value = parse_json(draft).map_err(refused)?;
    let draft: ReferralDraft =
        serde_json::from_value(value).map_err(|_| ReferralIssueError::InvalidDraft)?;
    let mut referral = Referral {
        referral_version: draft.referral_version,
        referral_id: draft.referral_id,
        content_trust: draft.content_trust,
        outside_systems: draft.outside_systems,
        world_id: draft.world_id,
        profile: draft.profile,
        endpoint_url: draft.endpoint_url,
        retention_seconds: draft.retention_seconds,
        issued_at: draft.issued_at,
        expires_at: draft.expires_at,
        audience: draft.audience,
        alg: key.alg(),
        referrer_key_id: key.key_id().to_owned(),
        referrer_pubkey_b64: encode_base64(key.pubkey()),
        signature_b64: String::new(),
        summary: draft.summary,
        steward_note: draft.steward_note,
        copying_terms: draft.copying_terms,
    };
    let signature = key
        .sign(
            build_referral_preimage(&referral).as_bytes(),
            options.randomness,
        )
        .map_err(ReferralIssueError::Signing)?;
    referral.signature_b64 = encode_base64(&signature);
    let mut file = serde_json::to_string_pretty(&referral)
        .map_err(|_| refused(ReferralError::InvalidSchema))?;
    file.push('\n');
    let trusted = [referral.referrer_key_id];
    let audiences: Vec<String> = referral.audience.into_iter().collect();
    let report = verify_referral(
        &file,
        &ReferralOptions {
            now: options.now,
            trusted_key_ids: &trusted,
            audiences: &audiences,
            require_audience: false,
            seen: None,
            revocations: None,
        },
        &DefaultSealVerifier,
    )
    .map_err(refused)?;
    Ok(SignedReferral { file, report })
}
