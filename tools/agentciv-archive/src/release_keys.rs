//! The release key set (`agentciv-release-keys/0.1-draft`), release key statements
//! (`agentciv-release-key-statement/0.1-draft`), and file seal sets pinned to a key set.
//!
//! The key set is a public file kept in the repository under `release/keys/keyset.json`. It
//! lists public keys only. Rules checked here:
//!
//! 1. Every `key_id` is the one its `alg` and public key derive, and names and ids are unique.
//! 2. Keys introduced as `genesis` come first. They are trusted on first use through the
//!    repository history; nothing in the file can prove them.
//! 3. Every later key names a transition statement (`transitions/<stem>.json`, action `add`)
//!    that repeats the key's public fields. The statement must carry a valid file seal from the
//!    new key itself and from at least one key listed earlier that is not revoked.
//! 4. A retired key may name a retirement statement (`transitions/<stem>.json`, action `retire`)
//!    whose `created_at` matches `status_changed_at` while retired. When named, the statement
//!    must carry a valid file seal from the retired key itself.
//! 5. A revoked key may name a revocation statement (`revocations/<stem>.json`, action
//!    `revoke`). When it does, the statement must carry a valid file seal from the revoked key
//!    itself or from another key in the set that is not revoked. Key-set succession
//!    (`release_trust`) requires a verified retirement or revocation statement sealed by the
//!    affected key itself for every status change.
//!
//! A file seal set over a subject is satisfied only when every `active` key in the key set has
//! a valid seal over it. Seals from keys that are not active in the key set are reported and
//! ignored. This is the seal-set rule (all pinned keys, no stripping) applied to file seals.
//!
//! These checks show continuity of key possession inside one copy of the key set. They do not
//! show that the copy is the right one: a verifier should take it from a source it trusts, such
//! as the repository history at a known commit.

use crate::file_seal::{
    FileSealError, FileSealExpectation, FileSealPurpose, check_file_seal, parse_file_seal,
    sha256_hex, verify_file_seal,
};
use crate::issue::canonical_utc;
use crate::json;
use crate::seal::{SealAlgorithm, SealVerifier, compute_key_id, decode_base64_canonical};
use crate::seal_crypto::PQ_SEAL_ENABLED;
use crate::seal_set::{
    FAILURE_INCOMPLETE, FAILURE_MEMBER_FAILED, KEY_MISSING, KEY_SATISFIED, MAX_SEAL_SET_MEMBERS,
    MEMBER_COUNTED, MEMBER_FAILED, MEMBER_UNPINNED,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeSet;
use std::sync::OnceLock;

pub const RELEASE_KEYS_VERSION: &str = "agentciv-release-keys/0.1-draft";
pub const KEY_STATEMENT_VERSION: &str = "agentciv-release-key-statement/0.1-draft";
pub const MAX_RELEASE_KEY_SET_BYTES: usize = 128 * 1024;
pub const MAX_KEY_STATEMENT_BYTES: usize = 16 * 1024;
pub const STATE_NO_RELEASE_KEY: &str = "no_release_key";
pub const STATE_KEYS_PUBLISHED: &str = "keys_published";
pub const GENESIS: &str = "genesis";
pub const NO_RELEASE_KEY_SUMMARY: &str = "no release key has been created yet";

const KEYS_SCHEMA: &str = include_str!("../../../schemas/release-keys.schema.json");
const STATEMENT_SCHEMA: &str = include_str!("../../../schemas/release-key-statement.schema.json");

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ReleaseKeyStatus {
    Active,
    Retired,
    Revoked,
}

/// One public key in the release key set.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReleaseKey {
    pub name: String,
    pub alg: SealAlgorithm,
    pub key_id: String,
    pub pubkey_b64: String,
    pub not_before: String,
    pub status: ReleaseKeyStatus,
    pub introduced_by: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status_changed_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub retirement: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revocation: Option<String>,
}

/// The release key set.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReleaseKeySet {
    pub keyset_version: String,
    pub state: String,
    pub keys: Vec<ReleaseKey>,
}

impl ReleaseKeySet {
    pub fn active_keys(&self) -> impl Iterator<Item = &ReleaseKey> {
        self.keys
            .iter()
            .filter(|key| key.status == ReleaseKeyStatus::Active)
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StatementKey {
    #[serde(default)]
    name: Option<String>,
    alg: SealAlgorithm,
    key_id: String,
    #[serde(default)]
    pubkey_b64: Option<String>,
    #[serde(default)]
    not_before: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct KeyStatement {
    #[allow(dead_code)]
    statement_version: String,
    action: String,
    key: StatementKey,
    created_at: String,
    #[serde(default)]
    reason: Option<String>,
    #[serde(default)]
    #[allow(dead_code)]
    note: Option<String>,
}

fn compiled(
    schema: &'static str,
    cell: &'static OnceLock<jsonschema::Validator>,
) -> &'static jsonschema::Validator {
    cell.get_or_init(|| {
        let schema: Value = serde_json::from_str(schema).expect("bundled schema parses");
        jsonschema::options()
            .should_validate_formats(true)
            .build(&schema)
            .expect("bundled schema compiles")
    })
}

fn keys_validator() -> &'static jsonschema::Validator {
    static CELL: OnceLock<jsonschema::Validator> = OnceLock::new();
    compiled(KEYS_SCHEMA, &CELL)
}

fn statement_validator() -> &'static jsonschema::Validator {
    static CELL: OnceLock<jsonschema::Validator> = OnceLock::new();
    compiled(STATEMENT_SCHEMA, &CELL)
}

/// Parse and check a release key set: schema, state, unique names and ids, `key_id` binding,
/// canonical times, and genesis keys first. Every failure is `invalid_release_key_set`.
pub fn parse_release_key_set(input: &str) -> Result<ReleaseKeySet, FileSealError> {
    const INVALID: FileSealError = FileSealError::InvalidReleaseKeySet;
    if input.len() > MAX_RELEASE_KEY_SET_BYTES {
        return Err(INVALID);
    }
    let value = json::parse(input).map_err(|_| INVALID)?;
    if !keys_validator().is_valid(&value) {
        return Err(INVALID);
    }
    let set: ReleaseKeySet = serde_json::from_value(value).map_err(|_| INVALID)?;
    if set.keys.is_empty() != (set.state == STATE_NO_RELEASE_KEY) {
        return Err(INVALID);
    }
    let mut names = BTreeSet::new();
    let mut ids = BTreeSet::new();
    let mut statements = BTreeSet::new();
    let mut later = false;
    for key in &set.keys {
        if !names.insert(key.name.as_str()) || !ids.insert(key.key_id.as_str()) {
            return Err(INVALID);
        }
        let pubkey = decode_base64_canonical(&key.pubkey_b64).map_err(|_| INVALID)?;
        if pubkey.len() != key.alg.pubkey_len() || key.key_id != compute_key_id(key.alg, &pubkey) {
            return Err(INVALID);
        }
        let Some(nb) = canonical_utc(&key.not_before) else {
            return Err(INVALID);
        };
        if let Some(changed) = key.status_changed_at.as_deref() {
            let Some(sc) = canonical_utc(changed) else {
                return Err(INVALID);
            };
            if sc < nb {
                return Err(INVALID);
            }
        }
        if key.introduced_by == GENESIS {
            if later {
                return Err(INVALID);
            }
        } else {
            later = true;
            if !statements.insert(key.introduced_by.as_str()) {
                return Err(INVALID);
            }
        }
        if let Some(retirement) = key.retirement.as_deref()
            && !statements.insert(retirement)
        {
            return Err(INVALID);
        }
        if let Some(revocation) = key.revocation.as_deref()
            && !statements.insert(revocation)
        {
            return Err(INVALID);
        }
    }
    if set
        .keys
        .first()
        .is_some_and(|key| key.introduced_by != GENESIS)
    {
        return Err(INVALID);
    }
    Ok(set)
}

// ---------------------------------------------------------------------------
// File seal sets
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileSealSetMemberReport {
    pub index: usize,
    pub alg: Option<SealAlgorithm>,
    pub key_id: Option<String>,
    /// Whether the seal names an active key (or could not be read).
    pub pinned: bool,
    pub verified: bool,
    pub error: Option<String>,
    /// `counted`, `unpinned_ignored`, or `failed`.
    pub status: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileSealSetKeyReport {
    pub name: String,
    pub alg: SealAlgorithm,
    pub key_id: String,
    /// `satisfied` or `missing`.
    pub status: String,
    pub member: Option<usize>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileSealSetReport {
    pub policy_satisfied: bool,
    /// `seal_set_member_failed` and `seal_set_incomplete`, in that order, for each rule that
    /// failed.
    pub failures: Vec<String>,
    pub purpose: FileSealPurpose,
    pub subject_name: String,
    pub subject_bytes: u64,
    pub subject_sha256: String,
    pub required_keys: Vec<FileSealSetKeyReport>,
    pub members: Vec<FileSealSetMemberReport>,
    pub verification_scope: String,
    pub pq_seal_feature_enabled: bool,
    pub source_authenticity: String,
    pub build_provenance: String,
    pub authority_transferred: bool,
}

/// Verify file seals over `subject` against a release key set: every `active` key must have a
/// valid seal with the expected purpose and name, claimed no earlier than the key's
/// `not_before`.
///
/// Returns `Err` for a key set without an active key, or for no members or more than
/// [`MAX_SEAL_SET_MEMBERS`]. Member failures and missing keys are reported with
/// `policy_satisfied = false`.
pub fn verify_file_seal_set<V: SealVerifier + ?Sized>(
    subject: &[u8],
    seals: &[&str],
    keys: &ReleaseKeySet,
    expectation: &FileSealExpectation<'_>,
    verifier: &V,
) -> Result<FileSealSetReport, FileSealError> {
    let required: Vec<&ReleaseKey> = keys.active_keys().collect();
    if required.is_empty() {
        return Err(FileSealError::NoActiveReleaseKey);
    }
    if seals.is_empty() || seals.len() > MAX_SEAL_SET_MEMBERS {
        return Err(FileSealError::SealSetMemberCount);
    }
    let mut members = Vec::with_capacity(seals.len());
    for (index, seal) in seals.iter().enumerate() {
        let named = parse_file_seal(seal)
            .ok()
            .map(|seal| (seal.alg, seal.key_id));
        let key = named.as_ref().and_then(|(alg, key_id)| {
            required
                .iter()
                .find(|key| key.alg == *alg && key.key_id == *key_id)
        });
        let pinned = named.is_none() || key.is_some();
        let outcome =
            check_file_seal(subject, seal, expectation, verifier).and_then(|report| match key {
                Some(key) if canonical_utc(&report.sealed_at) < canonical_utc(&key.not_before) => {
                    Err(FileSealError::SealedBeforeKeyNotBefore)
                }
                _ => Ok(()),
            });
        let status = match (pinned, outcome.is_ok()) {
            (false, _) => MEMBER_UNPINNED,
            (true, true) => MEMBER_COUNTED,
            (true, false) => MEMBER_FAILED,
        };
        members.push(FileSealSetMemberReport {
            index,
            alg: named.as_ref().map(|(alg, _)| *alg),
            key_id: named.map(|(_, key_id)| key_id),
            pinned,
            verified: outcome.is_ok(),
            error: outcome.err().map(|error| error.code().to_owned()),
            status: status.to_owned(),
        });
    }
    let required_keys: Vec<FileSealSetKeyReport> = required
        .iter()
        .map(|key| {
            let member = members
                .iter()
                .find(|member| {
                    member.status == MEMBER_COUNTED
                        && member.key_id.as_deref() == Some(key.key_id.as_str())
                })
                .map(|member| member.index);
            FileSealSetKeyReport {
                name: key.name.clone(),
                alg: key.alg,
                key_id: key.key_id.clone(),
                status: if member.is_some() {
                    KEY_SATISFIED
                } else {
                    KEY_MISSING
                }
                .to_owned(),
                member,
            }
        })
        .collect();
    let mut failures = Vec::new();
    if members.iter().any(|member| member.status == MEMBER_FAILED) {
        failures.push(FAILURE_MEMBER_FAILED.to_owned());
    }
    if required_keys.iter().any(|key| key.status == KEY_MISSING) {
        failures.push(FAILURE_INCOMPLETE.to_owned());
    }
    Ok(FileSealSetReport {
        policy_satisfied: failures.is_empty(),
        failures,
        purpose: expectation.purpose,
        subject_name: expectation.subject_name.to_owned(),
        subject_bytes: subject.len() as u64,
        subject_sha256: sha256_hex(subject),
        required_keys,
        members,
        verification_scope: "file_seal_set_all_active_release_keys".to_owned(),
        pq_seal_feature_enabled: PQ_SEAL_ENABLED,
        source_authenticity: "key_possession_verified_only".to_owned(),
        build_provenance: "not_established_by_a_file_seal".to_owned(),
        authority_transferred: false,
    })
}

// ---------------------------------------------------------------------------
// Key set continuity
// ---------------------------------------------------------------------------

pub const INTRODUCTION_GENESIS: &str = "genesis_trust_on_first_use";
pub const INTRODUCTION_VERIFIED: &str = "transition_verified";
pub const RETIREMENT_NOT_RETIRED: &str = "not_retired";
pub const RETIREMENT_WITHOUT_STATEMENT: &str = "retired_without_statement";
pub const RETIREMENT_VERIFIED: &str = "statement_verified";
pub const REVOCATION_NOT_REVOKED: &str = "not_revoked";
pub const REVOCATION_WITHOUT_STATEMENT: &str = "revoked_without_statement";
pub const REVOCATION_VERIFIED: &str = "statement_verified";
pub const CHECK_FAILED: &str = "failed";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReleaseKeyReport {
    pub name: String,
    pub alg: SealAlgorithm,
    pub key_id: String,
    pub status: ReleaseKeyStatus,
    pub not_before: String,
    pub introduced_by: String,
    /// `genesis_trust_on_first_use`, `transition_verified`, or `failed`.
    pub introduction: String,
    /// Earlier keys, not revoked, whose seal over the transition statement verified.
    pub introducer_key_ids: Vec<String>,
    /// `not_retired`, `retired_without_statement`, `statement_verified`, or `failed`.
    pub retirement: String,
    /// Keys whose seal over the retirement statement verified (always includes the retired key
    /// itself when verified).
    pub retirement_signer_key_ids: Vec<String>,
    /// `not_revoked`, `revoked_without_statement`, `statement_verified`, or `failed`.
    pub revocation: String,
    /// The `reason` of a verified revocation statement (`key_compromise`, `key_loss`,
    /// `superseded`, or `unspecified`), otherwise `null`.
    pub revocation_reason: Option<String>,
    /// Keys whose seal over the revocation statement verified.
    pub revocation_signer_key_ids: Vec<String>,
    pub error: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReleaseKeySetReport {
    pub valid: bool,
    pub keyset_version: String,
    pub state: String,
    pub summary: String,
    pub active_keys: usize,
    pub keys: Vec<ReleaseKeyReport>,
    pub bootstrap: String,
    pub pq_seal_feature_enabled: bool,
    pub source_authenticity: String,
    pub authority_transferred: bool,
}

fn seal_path(statement_path: &str, key_id: &str) -> String {
    let stem = statement_path
        .strip_suffix(".json")
        .unwrap_or(statement_path);
    format!("{stem}.{key_id}.seal.json")
}

fn subject_name(statement_path: &str) -> &str {
    statement_path
        .rsplit_once('/')
        .map_or(statement_path, |(_, name)| name)
}

fn parse_statement(text: &str, action: &str) -> Result<KeyStatement, &'static str> {
    if text.len() > MAX_KEY_STATEMENT_BYTES {
        return Err("key_statement_invalid");
    }
    let value = json::parse(text).map_err(|_| "key_statement_invalid")?;
    if !statement_validator().is_valid(&value) {
        return Err("key_statement_invalid");
    }
    let statement: KeyStatement =
        serde_json::from_value(value).map_err(|_| "key_statement_invalid")?;
    if statement.action != action || canonical_utc(&statement.created_at).is_none() {
        return Err("key_statement_invalid");
    }
    Ok(statement)
}

/// Verify the seal `signer` should have left over the statement at `path`. `Ok(false)` means
/// no seal file exists for that signer.
fn statement_seal<V: SealVerifier + ?Sized>(
    path: &str,
    statement: &str,
    signer: &ReleaseKey,
    load: &dyn Fn(&str) -> Option<String>,
    verifier: &V,
) -> Result<bool, &'static str> {
    let Some(seal) = load(&seal_path(path, &signer.key_id)) else {
        return Ok(false);
    };
    let expectation = FileSealExpectation {
        purpose: FileSealPurpose::ReleaseKeyStatement,
        subject_name: subject_name(path),
    };
    verify_file_seal(
        statement.as_bytes(),
        &seal,
        &expectation,
        &[signer.key_id.as_str()],
        verifier,
    )
    .map(|_| true)
    .map_err(FileSealError::code)
}

fn check_transition<V: SealVerifier + ?Sized>(
    key: &ReleaseKey,
    earlier: &[ReleaseKey],
    load: &dyn Fn(&str) -> Option<String>,
    verifier: &V,
) -> Result<Vec<String>, &'static str> {
    let path = key.introduced_by.as_str();
    let text = load(path).ok_or("transition_statement_missing")?;
    let statement = parse_statement(&text, "add")?;
    let same = statement.key.name.as_deref() == Some(key.name.as_str())
        && statement.key.alg == key.alg
        && statement.key.key_id == key.key_id
        && statement.key.pubkey_b64.as_deref() == Some(key.pubkey_b64.as_str())
        && statement.key.not_before.as_deref() == Some(key.not_before.as_str());
    if !same {
        return Err("transition_statement_mismatch");
    }
    if !statement_seal(path, &text, key, load, verifier)? {
        return Err("transition_self_seal_missing");
    }
    let mut introducers = Vec::new();
    for signer in earlier
        .iter()
        .filter(|signer| signer.status != ReleaseKeyStatus::Revoked)
    {
        if statement_seal(path, &text, signer, load, verifier)? {
            introducers.push(signer.key_id.clone());
        }
    }
    if introducers.is_empty() {
        return Err("transition_not_sealed_by_an_existing_key");
    }
    Ok(introducers)
}

/// A retirement outcome and the verified signers over its statement.
type Retirement = (&'static str, Vec<String>);

fn check_retirement<V: SealVerifier + ?Sized>(
    key: &ReleaseKey,
    all: &[ReleaseKey],
    load: &dyn Fn(&str) -> Option<String>,
    verifier: &V,
) -> Result<Retirement, &'static str> {
    let Some(path) = key.retirement.as_deref() else {
        let outcome = if key.status == ReleaseKeyStatus::Retired {
            RETIREMENT_WITHOUT_STATEMENT
        } else {
            RETIREMENT_NOT_RETIRED
        };
        return Ok((outcome, Vec::new()));
    };
    let text = load(path).ok_or("retirement_statement_missing")?;
    let statement = parse_statement(&text, "retire")?;
    let matches_key = statement.key.alg == key.alg && statement.key.key_id == key.key_id;
    let matches_time = key.status != ReleaseKeyStatus::Retired
        || key.status_changed_at.as_deref() == Some(statement.created_at.as_str());
    if !matches_key || !matches_time {
        return Err("retirement_statement_mismatch");
    }
    if !statement_seal(path, &text, key, load, verifier)? {
        return Err("retirement_self_seal_missing");
    }
    let mut signers = vec![key.key_id.clone()];
    for signer in all
        .iter()
        .filter(|signer| signer.key_id != key.key_id && signer.status != ReleaseKeyStatus::Revoked)
    {
        if statement_seal(path, &text, signer, load, verifier)? {
            signers.push(signer.key_id.clone());
        }
    }
    Ok((RETIREMENT_VERIFIED, signers))
}

/// A revocation outcome, its reason, and the verified signers over its statement.
type Revocation = (&'static str, Option<String>, Vec<String>);

fn check_revocation<V: SealVerifier + ?Sized>(
    key: &ReleaseKey,
    all: &[ReleaseKey],
    load: &dyn Fn(&str) -> Option<String>,
    verifier: &V,
) -> Result<Revocation, &'static str> {
    if key.status != ReleaseKeyStatus::Revoked {
        return Ok((REVOCATION_NOT_REVOKED, None, Vec::new()));
    }
    let Some(path) = key.revocation.as_deref() else {
        return Ok((REVOCATION_WITHOUT_STATEMENT, None, Vec::new()));
    };
    let text = load(path).ok_or("revocation_statement_missing")?;
    let statement = parse_statement(&text, "revoke")?;
    if statement.key.alg != key.alg || statement.key.key_id != key.key_id {
        return Err("revocation_statement_mismatch");
    }
    let Some(stmt_created) = canonical_utc(&statement.created_at) else {
        return Err("revocation_statement_invalid");
    };
    let Some(changed_str) = key.status_changed_at.as_deref() else {
        return Err("revocation_statement_mismatch");
    };
    let Some(changed_at) = canonical_utc(changed_str) else {
        return Err("revocation_statement_mismatch");
    };
    // `status_changed_at` cannot be backdated before the signed revocation statement's
    // `created_at`, preventing an unsigned edit to `keyset.json` from pushing a revoked or
    // compromised key before an earlier `trusted_time` to drop it from historical verification.
    if changed_at < stmt_created {
        return Err("revocation_statement_mismatch");
    }
    let mut signers = Vec::new();
    for signer in all
        .iter()
        .filter(|signer| signer.key_id == key.key_id || signer.status != ReleaseKeyStatus::Revoked)
    {
        if statement_seal(path, &text, signer, load, verifier)? {
            signers.push(signer.key_id.clone());
        }
    }
    if signers.is_empty() {
        return Err("revocation_statement_not_sealed");
    }
    Ok((REVOCATION_VERIFIED, statement.reason, signers))
}

/// Verify a release key set and the statements it names. `load` returns the text of a file
/// named by a path relative to the key set's directory (`transitions/...`, `revocations/...`),
/// or `None` when it does not exist.
///
/// Returns `Err(invalid_release_key_set)` when the key set itself is malformed. Statement and
/// seal failures are reported per key with `valid = false`.
pub fn verify_release_key_set<V: SealVerifier + ?Sized>(
    keyset_input: &str,
    load: &dyn Fn(&str) -> Option<String>,
    verifier: &V,
) -> Result<ReleaseKeySetReport, FileSealError> {
    let set = parse_release_key_set(keyset_input)?;
    let mut reports = Vec::with_capacity(set.keys.len());
    for (index, key) in set.keys.iter().enumerate() {
        let introduction = if key.introduced_by == GENESIS {
            Ok(Vec::new())
        } else {
            check_transition(key, &set.keys[..index], load, verifier)
        };
        let retirement = check_retirement(key, &set.keys, load, verifier);
        let revocation = check_revocation(key, &set.keys, load, verifier);
        let error = introduction
            .as_ref()
            .err()
            .or(retirement.as_ref().err())
            .or(revocation.as_ref().err())
            .map(|code| (*code).to_owned());
        let (retirement_status, retirement_signer_key_ids) = match retirement {
            Ok((outcome, signers)) => (outcome, signers),
            Err(_) => (CHECK_FAILED, Vec::new()),
        };
        let (revocation_status, revocation_reason, revocation_signer_key_ids) = match revocation {
            Ok((outcome, reason, signers)) => (outcome, reason, signers),
            Err(_) => (CHECK_FAILED, None, Vec::new()),
        };
        reports.push(ReleaseKeyReport {
            name: key.name.clone(),
            alg: key.alg,
            key_id: key.key_id.clone(),
            status: key.status,
            not_before: key.not_before.clone(),
            introduced_by: key.introduced_by.clone(),
            introduction: match (&introduction, key.introduced_by == GENESIS) {
                (Err(_), _) => CHECK_FAILED,
                (Ok(_), true) => INTRODUCTION_GENESIS,
                (Ok(_), false) => INTRODUCTION_VERIFIED,
            }
            .to_owned(),
            introducer_key_ids: introduction.unwrap_or_default(),
            retirement: retirement_status.to_owned(),
            retirement_signer_key_ids,
            revocation_reason,
            revocation: revocation_status.to_owned(),
            revocation_signer_key_ids,
            error,
        });
    }
    let active_keys = set.active_keys().count();
    let summary = if set.keys.is_empty() {
        NO_RELEASE_KEY_SUMMARY.to_owned()
    } else {
        format!("{} keys listed, {active_keys} active", set.keys.len())
    };
    Ok(ReleaseKeySetReport {
        valid: reports.iter().all(|key| key.error.is_none()),
        keyset_version: set.keyset_version,
        state: set.state,
        summary,
        active_keys,
        keys: reports,
        bootstrap: "genesis_keys_are_trust_on_first_use_through_repository_history".to_owned(),
        pq_seal_feature_enabled: PQ_SEAL_ENABLED,
        source_authenticity: "key_possession_verified_only".to_owned(),
        authority_transferred: false,
    })
}
