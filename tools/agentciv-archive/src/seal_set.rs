//! Seal sets: independent seals over the same bundle, accepted only when every key the
//! verifier pinned has a valid seal.
//!
//! A seal set is not a new file format. Its members are ordinary seals, each optionally
//! followed by its own renewals, made independently (for example one RFC 10073
//! `ed25519+ml-dsa-65` seal and one FIPS 205 `slh-dsa-sha2-128s` seal). The verifier supplies
//! `required_seal_keys` in its local policy; nothing in a seal can add, remove, or change a
//! required key.
//!
//! Rule, evaluated at the evaluation time `E` with the policy's weak dates:
//!
//! 1. Every member is verified as a chain (`verify_seal_chain` rules). A member that fails and
//!    names a required key, or whose keys cannot be read, makes the set fail
//!    (`seal_set_member_failed`). A member whose links name only unpinned keys is reported and
//!    ignored: it is neither trusted nor fatal.
//! 2. A required key whose algorithm is not weak at `E` is satisfied by a verified link (seal
//!    or renewal) signed by that exact key. If none exists the set is incomplete
//!    (`seal_set_incomplete`).
//! 3. A required key whose algorithm is weak at `E` never satisfies the set on its own. It is
//!    reported as `protected_by_renewal` when a link under it is protected by a later,
//!    time-anchored renewal under the renewal-chain rules, and otherwise as `dropped_weak`.
//!    Either way it is not required.
//! 4. The set is satisfied only if at least one required key is not weak at `E`
//!    (`no_strong_member` otherwise).
//!
//! All-of acceptance over pinned keys means a forger must break every algorithm the policy has
//! not marked weak. A seal set shows only that the holders of the pinned keys each signed the
//! same bundle root; it does not establish identity, authority, truth, time, or copying
//! permission.

use crate::renewal::{
    ChainLinkReport, POLICY_PROTECTED, POLICY_UNPROTECTED, RequiredSealKey, SealPolicy,
    parse_renewal_document, verify_chain_with_summary,
};
use crate::seal::{
    SealAlgorithm, SealError, SealVerifier, compute_root_digest, parse_seal_document,
};
use crate::timestamp::format_utc_seconds;
use serde::{Deserialize, Serialize};

/// Most members one seal set may hold.
pub const MAX_SEAL_SET_MEMBERS: usize = 16;

pub const MEMBER_COUNTED: &str = "counted";
pub const MEMBER_UNPINNED: &str = "unpinned_ignored";
pub const MEMBER_FAILED: &str = "failed";

pub const KEY_SATISFIED: &str = "satisfied";
pub const KEY_MISSING: &str = "missing";
pub const KEY_PROTECTED: &str = "protected_by_renewal";
pub const KEY_DROPPED_WEAK: &str = "dropped_weak";

pub const FAILURE_MEMBER_FAILED: &str = "seal_set_member_failed";
pub const FAILURE_INCOMPLETE: &str = "seal_set_incomplete";
pub const FAILURE_NO_STRONG_MEMBER: &str = "no_strong_member";

/// One member of a seal set: a seal file followed by its renewals, in chain order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SealSetMember<'a> {
    pub seal: &'a str,
    pub renewals: &'a [&'a str],
}

/// The signing key a link names, read without verifying it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinkKey {
    pub alg: SealAlgorithm,
    pub key_id: String,
}

/// Per-member report.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SealSetMemberReport {
    pub index: usize,
    pub link_count: usize,
    /// The key each link names, or `null` for a link whose JSON could not be read.
    pub link_keys: Vec<Option<LinkKey>>,
    /// Whether any link names a required key (or a link could not be read).
    pub pinned: bool,
    pub chain_verified: bool,
    pub error: Option<String>,
    pub error_link: Option<usize>,
    /// `counted`, `unpinned_ignored`, or `failed`.
    pub status: String,
    /// Chain links with their policy outcome when the chain verified.
    pub links: Vec<ChainLinkReport>,
}

/// Per-required-key report.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RequiredKeyReport {
    pub alg: SealAlgorithm,
    pub key_id: String,
    pub algorithm_weak_after: Option<String>,
    pub weak_at_evaluation_time: bool,
    /// `satisfied`, `missing`, `protected_by_renewal`, or `dropped_weak`.
    pub status: String,
    pub member: Option<usize>,
    pub link: Option<usize>,
}

/// Whole-set report.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SealSetReport {
    pub policy_satisfied: bool,
    /// `seal_set_member_failed`, `seal_set_incomplete`, and `no_strong_member`, in that order,
    /// for each rule that failed.
    pub failures: Vec<String>,
    pub evaluation_time: String,
    pub bundle_sha256: String,
    pub root_digest_sha256: String,
    pub record_count: usize,
    pub required_keys: Vec<RequiredKeyReport>,
    pub strong_required_keys: usize,
    pub members: Vec<SealSetMemberReport>,
    pub verification_scope: String,
    pub pq_seal_feature_enabled: bool,
    pub source_authenticity: String,
    pub authority_transferred: bool,
}

fn link_keys(member: &SealSetMember<'_>) -> Vec<Option<LinkKey>> {
    let seal = parse_seal_document(member.seal).ok().map(|seal| LinkKey {
        alg: seal.alg,
        key_id: seal.key_id,
    });
    std::iter::once(seal)
        .chain(member.renewals.iter().map(|renewal| {
            parse_renewal_document(renewal).ok().map(|renewal| LinkKey {
                alg: renewal.alg,
                key_id: renewal.key_id,
            })
        }))
        .collect()
}

fn is_required(required: &[RequiredSealKey], alg: SealAlgorithm, key_id: &str) -> bool {
    required
        .iter()
        .any(|key| key.alg == alg && key.key_id == key_id)
}

/// Verify a seal set over `bundle_input` against the keys `policy.required_seal_keys` pins,
/// evaluating weak algorithms at `evaluation_time` (POSIX seconds).
///
/// Returns `Err` for an invalid bundle, an invalid evaluation time, a policy without
/// `required_seal_keys`, or no members or more than [`MAX_SEAL_SET_MEMBERS`]. Member failures
/// and unmet requirements are reported with `policy_satisfied = false`.
pub fn verify_seal_set<V: SealVerifier + ?Sized>(
    bundle_input: &str,
    members: &[SealSetMember<'_>],
    policy: &SealPolicy,
    evaluation_time: i64,
    verifier: &V,
) -> Result<SealSetReport, SealError> {
    if policy.required_seal_keys.is_empty() {
        return Err(SealError::SealSetPolicyWithoutRequiredKeys);
    }
    if members.is_empty() || members.len() > MAX_SEAL_SET_MEMBERS {
        return Err(SealError::SealSetMemberCount);
    }
    let evaluation_text =
        format_utc_seconds(evaluation_time).ok_or(SealError::InvalidEvaluationTime)?;
    let summary = compute_root_digest(bundle_input)?;
    let required = &policy.required_seal_keys;

    let mut reports = Vec::with_capacity(members.len());
    for (index, member) in members.iter().enumerate() {
        let keys = link_keys(member);
        let pinned = keys.iter().any(|key| {
            key.as_ref()
                .is_none_or(|key| is_required(required, key.alg, &key.key_id))
        });
        let chain = verify_chain_with_summary(
            &summary,
            member.seal,
            member.renewals,
            policy,
            evaluation_time,
            verifier,
        );
        let (chain_verified, error, error_link, links) = match chain {
            Ok(report) => (true, None, None, report.links),
            Err(error) => (
                false,
                Some(error.error.code().to_owned()),
                Some(error.link_index),
                Vec::new(),
            ),
        };
        let status = match (pinned, chain_verified) {
            (false, _) => MEMBER_UNPINNED,
            (true, true) => MEMBER_COUNTED,
            (true, false) => MEMBER_FAILED,
        };
        reports.push(SealSetMemberReport {
            index,
            link_count: 1 + member.renewals.len(),
            link_keys: keys,
            pinned,
            chain_verified,
            error,
            error_link,
            status: status.to_owned(),
            links,
        });
    }

    let mut required_reports = Vec::with_capacity(required.len());
    for key in required {
        let weak_after = policy.weak_after(key.alg.as_str());
        let weak = policy.weak_at(key.alg.as_str(), evaluation_time);
        let found = reports
            .iter()
            .filter(|member| member.status == MEMBER_COUNTED)
            .flat_map(|member| member.links.iter().map(move |link| (member.index, link)))
            .filter(|(_, link)| link.alg == key.alg && link.key_id == key.key_id)
            .collect::<Vec<_>>();
        let chosen = if weak {
            found
                .iter()
                .find(|(_, link)| link.policy_status == POLICY_PROTECTED)
        } else {
            found
                .iter()
                .find(|(_, link)| link.policy_status != POLICY_UNPROTECTED)
        };
        let status = match (weak, chosen.is_some()) {
            (false, true) => KEY_SATISFIED,
            (false, false) => KEY_MISSING,
            (true, true) => KEY_PROTECTED,
            (true, false) => KEY_DROPPED_WEAK,
        };
        required_reports.push(RequiredKeyReport {
            alg: key.alg,
            key_id: key.key_id.clone(),
            algorithm_weak_after: weak_after.and_then(format_utc_seconds),
            weak_at_evaluation_time: weak,
            status: status.to_owned(),
            member: chosen.map(|(member, _)| *member),
            link: chosen.map(|(_, link)| link.index),
        });
    }

    let strong_required_keys = required_reports
        .iter()
        .filter(|key| !key.weak_at_evaluation_time)
        .count();
    let mut failures = Vec::new();
    if reports.iter().any(|member| member.status == MEMBER_FAILED) {
        failures.push(FAILURE_MEMBER_FAILED.to_owned());
    }
    if required_reports.iter().any(|key| key.status == KEY_MISSING) {
        failures.push(FAILURE_INCOMPLETE.to_owned());
    }
    if strong_required_keys == 0 {
        failures.push(FAILURE_NO_STRONG_MEMBER.to_owned());
    }
    Ok(SealSetReport {
        policy_satisfied: failures.is_empty(),
        failures,
        evaluation_time: evaluation_text,
        bundle_sha256: summary.bundle_sha256,
        root_digest_sha256: summary.root_digest_sha256,
        record_count: summary.record_count,
        required_keys: required_reports,
        strong_required_keys,
        members: reports,
        verification_scope:
            "seal_set_all_pinned_keys_structure_signatures_chains_time_anchors_and_policy"
                .to_owned(),
        pq_seal_feature_enabled: crate::seal_crypto::PQ_SEAL_ENABLED,
        source_authenticity: "key_possession_verified_only".to_owned(),
        authority_transferred: false,
    })
}
