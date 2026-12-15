//! A trust decision over file seals, made against trust inputs the verifier supplies itself.
//!
//! [`verify_file_seal_set`](crate::verify_file_seal_set) answers one question: does every
//! key that is `active` in this key set copy have a valid seal over these bytes? A verifier
//! deciding whether to rely on a release also needs to know why an answer is no, and what was
//! true at an earlier time it trusts. This module keeps those answers apart:
//!
//! - **Current authorization** at the decision time: every key that is `active` in the
//!   verifier's key set copy must have a valid seal, claimed no earlier than its `not_before`.
//!   This is the key set's present grant to issue or publish.
//! - **Historical verification** at a trusted time `T` that the verifier states explicitly
//!   (for example the time it recorded the seal digests in its own log). Every key that was
//!   required at `T` (its `not_before` is not later than `T` and it was still active then, by
//!   the recorded `status_changed_at`) must have a valid seal claimed within its `not_before`
//!   and `T`. A key revoked for suspected compromise never counts historically, because the
//!   compromise may predate the recorded change. A key retired, revoked as `superseded`, or
//!   revoked as `key_loss` keeps counting for times before its status changed.
//! - **Staleness of the trust inputs**: a verifier may state a time after which its key set
//!   copy must be refreshed. At or after that time no decision is made
//!   (`stale_trust_policy`), as in the expiry check of TUF root metadata.
//! - **Succession**: when the verifier holds an earlier copy, a newer copy is accepted only if
//!   it keeps every earlier key unchanged apart from a signed forward status change (a verified
//!   retirement or revocation statement sealed by the affected key itself), and each added key
//!   was introduced by a non-revoked key the earlier copy already listed (or by a key so
//!   introduced). This mirrors the old and new root check of TUF; TUF itself is not used.
//!
//! None of this establishes signing time beyond what the verifier states, the truth of the
//! sealed bytes, consent to publish them, or how they were built. A valid seal over a manifest
//! that lists a wrong digest is still a valid seal: the decision covers the bytes only.

use crate::file_seal::{FileSealError, FileSealExpectation, check_file_seal, sha256_hex};
use crate::issue::canonical_utc;
use crate::release_keys::{
    RETIREMENT_VERIFIED, REVOCATION_VERIFIED, ReleaseKey, ReleaseKeyReport, ReleaseKeySet,
    ReleaseKeySetReport, ReleaseKeyStatus, parse_release_key_set, verify_release_key_set,
};
use crate::seal::SealAlgorithm;
use crate::seal_crypto::PQ_SEAL_ENABLED;
use crate::seal_set::MAX_SEAL_SET_MEMBERS;
use crate::{SealVerifier, file_seal::parse_file_seal, timestamp::format_utc_seconds};
use serde::{Deserialize, Serialize};

/// The single outcome of a trust decision. Each value names a different situation; read the
/// report's `current_authorization` and `historical_verification` for the details.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TrustResult {
    /// The verifier's stated refresh time for its key set copy has passed. No decision.
    StaleTrustPolicy,
    /// No seal was supplied.
    Unsigned,
    /// The verifier's key set copy lists no key at all.
    NoTrustedKey,
    /// A seal that names a key in the key set, or that cannot be read, did not verify.
    SealInvalid,
    /// Every active key sealed the bytes; no trusted time was stated.
    ValidUnanchored,
    /// Every active key sealed the bytes, and every key required at the stated trusted time
    /// had a valid seal claimed no later than that time.
    ValidAtTrustedTime,
    /// Every active key sealed the bytes, and at least one of them is a replacement added
    /// after a key was revoked for `key_loss`.
    RecoveredAfterLoss,
    /// Not currently authorized; a seal comes from a key revoked for suspected compromise
    /// (`key_compromise`, `unspecified`, or revoked without a statement).
    SuspectedCompromise,
    /// Not currently authorized; a seal comes from a key revoked for `key_loss`.
    SignerLost,
    /// Not currently authorized; a seal comes from a key revoked as `superseded`: a signer
    /// whose write grant has ended without suspicion.
    CurrentGrantRevoked,
    /// Not currently authorized; a seal comes from a key that was retired as planned.
    PlannedRetirement,
    /// Not currently authorized, and no seal from a retired or revoked key explains it: an
    /// active key has no valid seal.
    RequiredSignerMissing,
}

impl TrustResult {
    pub const fn code(self) -> &'static str {
        match self {
            Self::StaleTrustPolicy => "stale_trust_policy",
            Self::Unsigned => "unsigned",
            Self::NoTrustedKey => "no_trusted_key",
            Self::SealInvalid => "seal_invalid",
            Self::ValidUnanchored => "valid_unanchored",
            Self::ValidAtTrustedTime => "valid_at_trusted_time",
            Self::RecoveredAfterLoss => "recovered_after_loss",
            Self::SuspectedCompromise => "suspected_compromise",
            Self::SignerLost => "signer_lost",
            Self::CurrentGrantRevoked => "current_grant_revoked",
            Self::PlannedRetirement => "planned_retirement",
            Self::RequiredSignerMissing => "required_signer_missing",
        }
    }
}

pub const AUTHORIZED: &str = "authorized";
pub const NOT_AUTHORIZED: &str = "not_authorized";
pub const NO_ACTIVE_KEY: &str = "no_active_key";
pub const NOT_EVALUATED_STALE: &str = "not_evaluated_stale_trust_inputs";
pub const VERIFIED_AT_TRUSTED_TIME: &str = "verified_at_trusted_time";
pub const NOT_VERIFIED_AT_TRUSTED_TIME: &str = "not_verified_at_trusted_time";
pub const NOT_EVALUATED_NO_TRUSTED_TIME: &str = "not_evaluated_no_trusted_time";
pub const KEY_SATISFIED: &str = "satisfied";
pub const KEY_MISSING: &str = "missing";
pub const KEY_REFUSED_COMPROMISE: &str = "refused_suspected_compromise";
pub const SUCCESSION_NOT_CHECKED: &str = "not_checked";
pub const SUCCESSION_VERIFIED: &str = "successor_verified";

const SUPERSEDED: &str = "superseded";
const KEY_LOSS: &str = "key_loss";

/// Trust inputs, all supplied by the verifier and never read from a seal or the sealed file.
pub struct ReleaseTrustInputs<'a> {
    /// The verifier's copy of `keyset.json`.
    pub keyset: &'a str,
    /// Loads statement and seal files named by the key set, relative to its directory.
    pub load: &'a dyn Fn(&str) -> Option<String>,
    /// An earlier key set copy the verifier already trusted, to check succession.
    pub previous_keyset: Option<&'a str>,
    /// The decision time (POSIX seconds).
    pub now: i64,
    /// A time the verifier states it trusts the sealed bytes and seals existed by.
    pub trusted_time: Option<i64>,
    /// The time from which the verifier's key set copy must be refreshed.
    pub keys_valid_until: Option<i64>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrustInputsReport {
    pub supplied_by: String,
    pub keyset_sha256: String,
    pub keyset_summary: String,
    pub keys_valid_until: Option<String>,
    pub stale: bool,
    pub previous_keyset_sha256: Option<String>,
    /// `not_checked` or `successor_verified`.
    pub succession: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrustMemberReport {
    pub index: usize,
    pub alg: Option<SealAlgorithm>,
    pub key_id: Option<String>,
    /// The key set's name for the key, or `null` when the key set does not list it.
    pub key_name: Option<String>,
    pub key_status: Option<ReleaseKeyStatus>,
    pub revocation_reason: Option<String>,
    pub verified: bool,
    pub error: Option<String>,
    pub sealed_at: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrustKeyOutcome {
    pub name: String,
    pub alg: SealAlgorithm,
    pub key_id: String,
    /// The key's status in the verifier's key set copy now.
    pub status_now: ReleaseKeyStatus,
    /// `satisfied`, `missing`, or `refused_suspected_compromise`.
    pub outcome: String,
    pub member: Option<usize>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CurrentAuthorization {
    pub evaluated_at: String,
    /// `authorized`, `not_authorized`, `no_active_key`, or `not_evaluated_stale_trust_inputs`.
    pub status: String,
    pub required_keys: Vec<TrustKeyOutcome>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HistoricalVerification {
    pub trusted_time: Option<String>,
    /// `stated_by_verifier`, or `null` without a trusted time.
    pub trusted_time_basis: Option<String>,
    /// `verified_at_trusted_time`, `not_verified_at_trusted_time`,
    /// `not_evaluated_no_trusted_time`, or `not_evaluated_stale_trust_inputs`.
    pub status: String,
    pub required_keys: Vec<TrustKeyOutcome>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReleaseTrustReport {
    pub result: TrustResult,
    pub purpose: crate::FileSealPurpose,
    pub subject_name: String,
    pub subject_bytes: u64,
    pub subject_sha256: String,
    pub trust_inputs: TrustInputsReport,
    pub members: Vec<TrustMemberReport>,
    pub current_authorization: CurrentAuthorization,
    pub historical_verification: HistoricalVerification,
    pub sealed_at_basis: String,
    pub content_truth: String,
    pub publication_consent: String,
    pub build_provenance: String,
    pub source_authenticity: String,
    pub authority_transferred: bool,
    pub pq_seal_feature_enabled: bool,
}

/// Whether a revoked key must be treated as possibly compromised. Only `superseded` and
/// `key_loss` revocations, made by a verified statement, are not.
fn suspected_compromise(key: &ReleaseKey, report: &ReleaseKeySetReport) -> bool {
    key.status == ReleaseKeyStatus::Revoked
        && !matches!(revocation_reason(key, report), Some(SUPERSEDED | KEY_LOSS))
}

fn revocation_reason<'a>(key: &ReleaseKey, report: &'a ReleaseKeySetReport) -> Option<&'a str> {
    report
        .keys
        .iter()
        .find(|entry| entry.key_id == key.key_id)
        .and_then(|entry| entry.revocation_reason.as_deref())
}

fn time(text: &str) -> i64 {
    // Key set times were checked to be canonical when the key set was parsed.
    canonical_utc(text).unwrap_or(i64::MAX)
}

fn status_rank(status: ReleaseKeyStatus) -> u8 {
    match status {
        ReleaseKeyStatus::Active => 0,
        ReleaseKeyStatus::Retired => 1,
        ReleaseKeyStatus::Revoked => 2,
    }
}

fn status_change_signed(key: &ReleaseKey, entry: &ReleaseKeyReport) -> bool {
    match key.status {
        ReleaseKeyStatus::Active => true,
        ReleaseKeyStatus::Retired => {
            entry.retirement == RETIREMENT_VERIFIED
                && entry
                    .retirement_signer_key_ids
                    .iter()
                    .any(|signer| signer == &key.key_id)
        }
        ReleaseKeyStatus::Revoked => {
            entry.revocation == REVOCATION_VERIFIED
                && entry
                    .revocation_signer_key_ids
                    .iter()
                    .any(|signer| signer == &key.key_id)
        }
    }
}

/// The TUF-style old and new check: `current` keeps every key of `previous` in place with the
/// same public fields, changes a status only forward (active, retired, revoked) with a verified
/// retirement or revocation statement sealed by the affected key itself, and adds keys only
/// through transitions sealed by a non-revoked key `previous` listed or a key added that way.
fn check_succession(
    previous: &ReleaseKeySet,
    current: &ReleaseKeySet,
    report: &ReleaseKeySetReport,
) -> bool {
    if previous.keys.is_empty() || current.keys.len() < previous.keys.len() {
        return false;
    }
    let kept = previous
        .keys
        .iter()
        .zip(current.keys.iter().zip(&report.keys))
        .all(|(old, (new, entry))| {
            let same = old.name == new.name
                && old.alg == new.alg
                && old.key_id == new.key_id
                && old.pubkey_b64 == new.pubkey_b64
                && old.not_before == new.not_before
                && old.introduced_by == new.introduced_by;
            let forward = if status_rank(new.status) > status_rank(old.status) {
                let retirement_kept = old
                    .retirement
                    .as_deref()
                    .is_none_or(|path| new.retirement.as_deref() == Some(path));
                let time_monotonic = old.status_changed_at.as_deref().is_none_or(|old_at| {
                    new.status_changed_at
                        .as_deref()
                        .is_some_and(|new_at| time(new_at) >= time(old_at))
                });
                retirement_kept && time_monotonic && status_change_signed(new, entry)
            } else {
                new.status == old.status
                    && new.status_changed_at == old.status_changed_at
                    && new.retirement == old.retirement
                    && new.revocation == old.revocation
            };
            same && forward
        });
    if !kept {
        return false;
    }
    let mut trusted: Vec<&str> = previous
        .keys
        .iter()
        .filter(|key| key.status != ReleaseKeyStatus::Revoked)
        .map(|key| key.key_id.as_str())
        .collect();
    for (key, entry) in current
        .keys
        .iter()
        .zip(&report.keys)
        .skip(previous.keys.len())
    {
        let introduced = entry
            .introducer_key_ids
            .iter()
            .any(|introducer| trusted.contains(&introducer.as_str()));
        if !introduced || !status_change_signed(key, entry) {
            return false;
        }
        if key.status != ReleaseKeyStatus::Revoked {
            trusted.push(key.key_id.as_str());
        }
    }
    true
}

struct Member {
    report: TrustMemberReport,
    sealed_at: Option<i64>,
}

fn read_members<V: SealVerifier + ?Sized>(
    subject: &[u8],
    seals: &[&str],
    set: &ReleaseKeySet,
    keys_report: &ReleaseKeySetReport,
    expectation: &FileSealExpectation<'_>,
    verifier: &V,
) -> Vec<Member> {
    seals
        .iter()
        .enumerate()
        .map(|(index, seal)| {
            let named = parse_file_seal(seal).ok();
            let key = named.as_ref().and_then(|seal| {
                set.keys
                    .iter()
                    .find(|key| key.alg == seal.alg && key.key_id == seal.key_id)
            });
            let outcome = check_file_seal(subject, seal, expectation, verifier);
            let sealed_at = outcome.as_ref().ok().map(|report| report.sealed_at.clone());
            Member {
                sealed_at: sealed_at.as_deref().and_then(canonical_utc),
                report: TrustMemberReport {
                    index,
                    alg: named.as_ref().map(|seal| seal.alg),
                    key_id: named.map(|seal| seal.key_id),
                    key_name: key.map(|key| key.name.clone()),
                    key_status: key.map(|key| key.status),
                    revocation_reason: key
                        .and_then(|key| revocation_reason(key, keys_report))
                        .map(str::to_owned),
                    verified: outcome.is_ok(),
                    error: outcome.err().map(|error| error.code().to_owned()),
                    sealed_at,
                },
            }
        })
        .collect()
}

/// The verified member that satisfies `key` with a claimed time in `[not_before, until]`.
fn satisfying(members: &[Member], key: &ReleaseKey, until: i64) -> Option<usize> {
    let not_before = time(&key.not_before);
    members
        .iter()
        .find(|member| {
            member.report.verified
                && member.report.key_id.as_deref() == Some(key.key_id.as_str())
                && member
                    .sealed_at
                    .is_some_and(|at| at >= not_before && at <= until)
        })
        .map(|member| member.report.index)
}

fn outcome(key: &ReleaseKey, outcome: &str, member: Option<usize>) -> TrustKeyOutcome {
    TrustKeyOutcome {
        name: key.name.clone(),
        alg: key.alg,
        key_id: key.key_id.clone(),
        status_now: key.status,
        outcome: outcome.to_owned(),
        member,
    }
}

fn current_authorization(set: &ReleaseKeySet, members: &[Member]) -> (bool, Vec<TrustKeyOutcome>) {
    let required: Vec<TrustKeyOutcome> = set
        .active_keys()
        .map(|key| {
            let member = satisfying(members, key, i64::MAX);
            let status = if member.is_some() {
                KEY_SATISFIED
            } else {
                KEY_MISSING
            };
            outcome(key, status, member)
        })
        .collect();
    let authorized = !required.is_empty() && required.iter().all(|key| key.member.is_some());
    (authorized, required)
}

/// Keys required at `trusted`: in force by then and not yet retired or revoked.
fn historical(
    set: &ReleaseKeySet,
    report: &ReleaseKeySetReport,
    members: &[Member],
    trusted: i64,
) -> (bool, Vec<TrustKeyOutcome>) {
    let required: Vec<TrustKeyOutcome> = set
        .keys
        .iter()
        .filter(|key| {
            time(&key.not_before) <= trusted
                && key
                    .status_changed_at
                    .as_deref()
                    .is_none_or(|changed| time(changed) > trusted)
        })
        .map(|key| {
            if suspected_compromise(key, report) {
                return outcome(key, KEY_REFUSED_COMPROMISE, None);
            }
            let member = satisfying(members, key, trusted);
            let status = if member.is_some() {
                KEY_SATISFIED
            } else {
                KEY_MISSING
            };
            outcome(key, status, member)
        })
        .collect();
    let verified = !required.is_empty() && required.iter().all(|key| key.outcome == KEY_SATISFIED);
    (verified, required)
}

/// Whether a counted active key was added after a key was revoked for `key_loss`.
fn relies_on_replacement(
    set: &ReleaseKeySet,
    report: &ReleaseKeySetReport,
    required: &[TrustKeyOutcome],
) -> bool {
    let lost: Vec<i64> = set
        .keys
        .iter()
        .filter(|key| {
            key.status == ReleaseKeyStatus::Revoked
                && revocation_reason(key, report) == Some(KEY_LOSS)
        })
        .filter_map(|key| key.status_changed_at.as_deref().map(time))
        .collect();
    required.iter().any(|outcome| {
        set.keys
            .iter()
            .find(|key| key.key_id == outcome.key_id)
            .is_some_and(|key| {
                key.introduced_by != crate::release_keys::GENESIS
                    && lost.iter().any(|at| time(&key.not_before) >= *at)
            })
    })
}

/// Why a set that is not currently authorized fails, from the verified seals of keys that are
/// no longer active, most serious first.
fn explain_not_authorized(
    set: &ReleaseKeySet,
    report: &ReleaseKeySetReport,
    members: &[Member],
) -> TrustResult {
    let inactive: Vec<&ReleaseKey> = members
        .iter()
        .filter(|member| member.report.verified)
        .filter_map(|member| {
            set.keys.iter().find(|key| {
                member.report.key_id.as_deref() == Some(key.key_id.as_str())
                    && key.status != ReleaseKeyStatus::Active
            })
        })
        .collect();
    let any = |test: &dyn Fn(&ReleaseKey) -> bool| inactive.iter().any(|key| test(key));
    if any(&|key| suspected_compromise(key, report)) {
        TrustResult::SuspectedCompromise
    } else if any(&|key| revocation_reason(key, report) == Some(KEY_LOSS)) {
        TrustResult::SignerLost
    } else if any(&|key| key.status == ReleaseKeyStatus::Revoked) {
        TrustResult::CurrentGrantRevoked
    } else if any(&|key| key.status == ReleaseKeyStatus::Retired) {
        TrustResult::PlannedRetirement
    } else {
        TrustResult::RequiredSignerMissing
    }
}

/// Decide whether to rely on file seals over `subject`, using only trust inputs the verifier
/// supplied.
///
/// Returns `Err` for trust inputs that cannot be used: a malformed key set
/// (`invalid_release_key_set`), a key set whose statements do not verify
/// (`release_key_set_unverified`), a newer key set that does not extend the earlier copy
/// (`release_key_set_not_a_successor`), a trusted time later than the decision time
/// (`invalid_trust_time`), more than [`MAX_SEAL_SET_MEMBERS`] seals, or an oversized subject.
/// Every other outcome, including no seal at all, is a report.
pub fn decide_release_trust<V: SealVerifier + ?Sized>(
    subject: &[u8],
    seals: &[&str],
    expectation: &FileSealExpectation<'_>,
    inputs: &ReleaseTrustInputs<'_>,
    verifier: &V,
) -> Result<ReleaseTrustReport, FileSealError> {
    if subject.len() > crate::MAX_SUBJECT_BYTES {
        return Err(FileSealError::SubjectTooLarge);
    }
    if seals.len() > MAX_SEAL_SET_MEMBERS {
        return Err(FileSealError::SealSetMemberCount);
    }
    let now_text = format_utc_seconds(inputs.now).ok_or(FileSealError::InvalidTrustTime)?;
    let trusted_text = inputs
        .trusted_time
        .map(|at| format_utc_seconds(at).ok_or(FileSealError::InvalidTrustTime))
        .transpose()?;
    if inputs.trusted_time.is_some_and(|at| at > inputs.now) {
        return Err(FileSealError::InvalidTrustTime);
    }
    let valid_until_text = inputs
        .keys_valid_until
        .map(|at| format_utc_seconds(at).ok_or(FileSealError::InvalidTrustTime))
        .transpose()?;
    let set = parse_release_key_set(inputs.keyset)?;
    let keys_report = verify_release_key_set(inputs.keyset, inputs.load, verifier)?;
    if !keys_report.valid {
        return Err(FileSealError::ReleaseKeySetUnverified);
    }
    let succession = match inputs.previous_keyset {
        Some(previous) => {
            let previous = parse_release_key_set(previous)?;
            if !check_succession(&previous, &set, &keys_report) {
                return Err(FileSealError::ReleaseKeySetNotASuccessor);
            }
            SUCCESSION_VERIFIED
        }
        None => SUCCESSION_NOT_CHECKED,
    };
    let stale = inputs
        .keys_valid_until
        .is_some_and(|until| inputs.now >= until);

    let members = read_members(subject, seals, &set, &keys_report, expectation, verifier);
    let (authorized, current_keys) = current_authorization(&set, &members);
    let (historically_verified, historical_keys) = match inputs.trusted_time {
        Some(trusted) => historical(&set, &keys_report, &members, trusted),
        None => (false, Vec::new()),
    };
    let damaged = members.iter().any(|member| {
        !member.report.verified
            && (member.report.key_id.is_none() || member.report.key_name.is_some())
    });

    let result = if stale {
        TrustResult::StaleTrustPolicy
    } else if seals.is_empty() {
        TrustResult::Unsigned
    } else if set.keys.is_empty() {
        TrustResult::NoTrustedKey
    } else if damaged {
        TrustResult::SealInvalid
    } else if authorized {
        if relies_on_replacement(&set, &keys_report, &current_keys) {
            TrustResult::RecoveredAfterLoss
        } else if historically_verified {
            TrustResult::ValidAtTrustedTime
        } else {
            TrustResult::ValidUnanchored
        }
    } else {
        explain_not_authorized(&set, &keys_report, &members)
    };

    let current_status = if stale {
        NOT_EVALUATED_STALE
    } else if set.active_keys().next().is_none() {
        NO_ACTIVE_KEY
    } else if authorized {
        AUTHORIZED
    } else {
        NOT_AUTHORIZED
    };
    let historical_status = match (stale, inputs.trusted_time, historically_verified) {
        (true, _, _) => NOT_EVALUATED_STALE,
        (false, None, _) => NOT_EVALUATED_NO_TRUSTED_TIME,
        (false, Some(_), true) => VERIFIED_AT_TRUSTED_TIME,
        (false, Some(_), false) => NOT_VERIFIED_AT_TRUSTED_TIME,
    };
    Ok(ReleaseTrustReport {
        result,
        purpose: expectation.purpose,
        subject_name: expectation.subject_name.to_owned(),
        subject_bytes: subject.len() as u64,
        subject_sha256: sha256_hex(subject),
        trust_inputs: TrustInputsReport {
            supplied_by: "verifier".to_owned(),
            keyset_sha256: sha256_hex(inputs.keyset.as_bytes()),
            keyset_summary: keys_report.summary.clone(),
            keys_valid_until: valid_until_text,
            stale,
            previous_keyset_sha256: inputs
                .previous_keyset
                .map(|previous| sha256_hex(previous.as_bytes())),
            succession: succession.to_owned(),
        },
        members: members.into_iter().map(|member| member.report).collect(),
        current_authorization: CurrentAuthorization {
            evaluated_at: now_text,
            status: current_status.to_owned(),
            required_keys: if stale { Vec::new() } else { current_keys },
        },
        historical_verification: HistoricalVerification {
            trusted_time_basis: trusted_text
                .as_ref()
                .map(|_| "stated_by_verifier".to_owned()),
            trusted_time: trusted_text,
            status: historical_status.to_owned(),
            required_keys: if stale { Vec::new() } else { historical_keys },
        },
        sealed_at_basis: crate::issue::SEALED_AT_BASIS.to_owned(),
        content_truth: "not_established".to_owned(),
        publication_consent: "not_established".to_owned(),
        build_provenance: "not_established_by_a_file_seal".to_owned(),
        source_authenticity: "key_possession_verified_only".to_owned(),
        authority_transferred: false,
        pq_seal_feature_enabled: PQ_SEAL_ENABLED,
    })
}
