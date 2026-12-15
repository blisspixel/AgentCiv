//! Local-first signed narrowing-only grant credentials (`agentciv-grant-credential/0.1-draft`).
//!
//! `schemas/grant-credential.schema.json` and `docs/GRANT_RECORDS.md` are the contract; this
//! module issues and verifies signed grant chains against caller-supplied local state (configured
//! operator keys, conserved-caveat reservations and usage, host-supplied seat continuity, and a
//! forward-only revocation log).
//!
//! A grant credential is an optional offline/local-first record, never an AgentCiv envelope,
//! never accepted by HTTP submission endpoints, never an admission gate for the civic floor, and
//! never authority over outside systems. Verification makes no reservation, grants nothing on its
//! own, and cancels no in-flight work.

use crate::issue::{IssueError, MlDsaRandomness, SealKey};
use crate::json;
use crate::seal::{
    SealAlgorithm, SealError, SealVerifier, compute_key_id, decode_base64_canonical, encode_base64,
};
use crate::seal_crypto::{DefaultSealVerifier, PQ_SEAL_ENABLED};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::sync::OnceLock;

pub const GRANT_CREDENTIAL_VERSION: &str = "agentciv-grant-credential/0.1-draft";
pub const GRANT_PREIMAGE_VERSION: &str = "agentciv-grant-v1";
pub const GRANT_CHAIN_VERSION: &str = "agentciv-grant-chain/0.1-draft";
pub const GRANT_LEDGER_VERSION: &str = "agentciv-grant-ledger/0.1-draft";
pub const GRANT_REVOCATIONS_VERSION: &str = "agentciv-grant-revocations/0.1-draft";

pub const MAX_GRANT_BYTES: usize = 64 * 1024;
pub const MAX_GRANT_CHAIN_BYTES: usize = 256 * 1024;
pub const MAX_LEDGER_BYTES: usize = 256 * 1024;
pub const MAX_REVOCATIONS_BYTES: usize = 256 * 1024;
pub const MAX_CHAIN_LEN: usize = 8;
pub const MAX_HUMANS: usize = 8;
pub const MAX_COMMANDS: usize = 64;
pub const MAX_LEDGER_ROWS: usize = 256;
pub const MAX_OPERATOR_KEYS: usize = 16;
pub const MAX_TIME: i64 = 253_402_300_799;
pub const MAX_COUNT: u64 = 1_000_000;

const SCHEMA: &str = include_str!("../../../schemas/grant-credential.schema.json");
const PURE_CAVEAT_NAMES: [&str; 4] = ["nbf", "exp", "world", "max_body_bytes"];
const CONSERVED_CAVEAT_NAMES: [&str; 2] = ["irreversible_actions", "spend_units"];
const CONTINUITY_VALUES: [&str; 3] = ["original", "restored_copy", "forked_copy"];
const REASON_CODES: [&str; 3] = [
    "planned_retirement",
    "current_grant_revoked",
    "suspected_compromise",
];

/// Whether `alg` may sign or be bound inside a grant credential. SLH-DSA is reserved for seals.
pub const fn grant_algorithm_allowed(alg: SealAlgorithm) -> bool {
    matches!(
        alg,
        SealAlgorithm::Ed25519 | SealAlgorithm::MlDsa65 | SealAlgorithm::Ed25519MlDsa65
    )
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GrantKey {
    pub alg: SealAlgorithm,
    pub key_id: String,
    pub pubkey_b64: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GrantScope {
    pub commands: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PureCaveats {
    pub nbf: i64,
    pub exp: i64,
    pub world: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_body_bytes: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConservedAllowance {
    pub max: u64,
    pub ledger: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GrantCaveats {
    pub pure: PureCaveats,
    pub conserved: BTreeMap<String, ConservedAllowance>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GrantRevocationRef {
    pub log: String,
    pub rid: String,
}

/// One signed grant credential (`agentciv-grant-credential/0.1-draft`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GrantCredential {
    pub credential_version: String,
    pub grant_id: String,
    pub parent: Option<String>,
    pub grantor: String,
    pub grantee: String,
    pub grantee_key: GrantKey,
    pub seat: [String; 4],
    pub accountable_human: Vec<String>,
    pub semantics: String,
    pub scope: GrantScope,
    pub caveats: GrantCaveats,
    pub redelegate_depth: u64,
    pub revocation: GrantRevocationRef,
    pub evidence: String,
    pub alg: SealAlgorithm,
    pub grantor_key_id: String,
    pub grantor_pubkey_b64: String,
    pub signature_b64: String,
}

/// Unsigned draft input to [`sign_grant`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GrantDraft {
    pub credential_version: String,
    pub parent: Option<String>,
    pub grantor: String,
    pub grantee: String,
    pub grantee_key: GrantKey,
    pub seat: [String; 4],
    pub accountable_human: Vec<String>,
    pub semantics: String,
    pub scope: GrantScope,
    pub caveats: GrantCaveats,
    pub redelegate_depth: u64,
    pub revocation: GrantRevocationRef,
    pub evidence: String,
}

/// Host-supplied runtime seat observation. Never supplied by the grantee.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DispatchRecord {
    pub seat: [String; 4],
    pub continuity: String,
}

/// Narrowing request input to [`narrow_grant`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NarrowDraft {
    pub grantee_key: GrantKey,
    pub dispatch: DispatchRecord,
    pub commands: Vec<String>,
    pub rid: String,
    #[serde(default)]
    pub nbf: Option<i64>,
    #[serde(default)]
    pub exp: Option<i64>,
    #[serde(default)]
    pub max_body_bytes: Option<u64>,
    #[serde(default)]
    pub conserved_max: BTreeMap<String, u64>,
    #[serde(default)]
    pub redelegate_depth: Option<u64>,
    #[serde(default)]
    pub extra_accountable_humans: Vec<String>,
}

/// Root-first presentation of signed grants with the host's dispatch record.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GrantChain {
    pub format: String,
    pub grants: Vec<GrantCredential>,
    pub dispatch: DispatchRecord,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReservationRow {
    pub parent: String,
    pub child: String,
    pub caveat: String,
    pub amount: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UsedRow {
    pub grant: String,
    pub caveat: String,
    pub amount: u64,
}

/// Local verifier ledger: trusted operator root key ids, conserved reservations, and usage.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GrantLedger {
    pub format: String,
    pub operator_key_ids: Vec<String>,
    pub reservations: Vec<ReservationRow>,
    pub used: Vec<UsedRow>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RevocationEntry {
    pub rid: String,
    pub revoked_at: i64,
    pub reason_code: String,
}

/// Local forward-only revocation log.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GrantRevocations {
    pub format: String,
    pub log: String,
    pub entries: Vec<RevocationEntry>,
}

/// Structured refusal from parsing, signing, narrowing, or verifying a grant chain.
/// Kept compact (64 bytes, `Copy`) so `Result<_, GrantRefusal>` carries no heap overhead.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GrantRefusal {
    pub code: &'static str,
    pub invariant: Option<&'static str>,
    pub index: Option<usize>,
    pub reason_code: Option<&'static str>,
}

impl GrantRefusal {
    pub const fn new(code: &'static str) -> Self {
        Self {
            code,
            invariant: None,
            index: None,
            reason_code: None,
        }
    }

    pub const fn invariant(code: &'static str, invariant: &'static str) -> Self {
        Self {
            code,
            invariant: Some(invariant),
            index: None,
            reason_code: None,
        }
    }

    pub const fn at(mut self, index: usize) -> Self {
        self.index = Some(index);
        self
    }

    pub const fn revoked(code: &'static str, index: usize, reason_code: &'static str) -> Self {
        Self {
            code,
            invariant: None,
            index: Some(index),
            reason_code: Some(reason_code),
        }
    }

    pub const fn effective(&self) -> Option<&'static str> {
        if self.reason_code.is_some() {
            Some("future_only")
        } else {
            None
        }
    }

    pub const fn in_flight(&self) -> Option<&'static str> {
        if self.reason_code.is_some() {
            Some("not_cancelled")
        } else {
            None
        }
    }

    /// Render the canonical JSON refusal object (including `outcome`, `authority`, and
    /// `outside_systems`, plus `effective`/`in_flight`/`reason_code` on revocation refusals).
    pub fn to_report_json(&self) -> Value {
        let mut obj = serde_json::Map::new();
        obj.insert("outcome".to_owned(), Value::from("refused"));
        obj.insert("code".to_owned(), Value::from(self.code));
        obj.insert(
            "invariant".to_owned(),
            self.invariant.map_or(Value::Null, Value::from),
        );
        obj.insert(
            "index".to_owned(),
            self.index.map_or(Value::Null, Value::from),
        );
        if let Some(reason) = self.reason_code {
            obj.insert("effective".to_owned(), Value::from("future_only"));
            obj.insert("in_flight".to_owned(), Value::from("not_cancelled"));
            obj.insert("reason_code".to_owned(), Value::from(reason));
        }
        obj.insert("authority".to_owned(), Value::from("none_created"));
        obj.insert("outside_systems".to_owned(), Value::from("not_granted"));
        Value::Object(obj)
    }
}

impl Serialize for GrantRefusal {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.to_report_json().serialize(serializer)
    }
}

impl fmt::Display for GrantRefusal {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.code)
    }
}

impl std::error::Error for GrantRefusal {}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GrantWindow {
    pub nbf: i64,
    pub exp: i64,
}

/// Report returned when a signed grant chain passes all cryptographic, narrowing, ledger, seat,
/// revocation, and time checks.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GrantVerificationReport {
    pub outcome: String,
    pub code: String,
    pub leaf: String,
    pub links: usize,
    pub grantee: String,
    pub grantee_key_id: String,
    pub seat: [String; 4],
    pub commands: Vec<String>,
    pub window: GrantWindow,
    pub accountable_human: Vec<String>,
    /// Human principals added after the root grant; treated as delegator claims until signed by
    /// those humans.
    pub added_unverified_humans: Vec<String>,
    pub remaining: BTreeMap<String, u64>,
    pub reservation: String,
    pub signatures: String,
    pub authority: String,
    pub outside_systems: String,
    pub pq_seal_feature_enabled: bool,
}

/// Output of [`sign_grant`] or [`narrow_grant`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IssuedGrant {
    pub credential: GrantCredential,
    pub file: String,
    pub preimage_utf8: String,
}

fn validator() -> &'static jsonschema::Validator {
    static VALIDATOR: OnceLock<jsonschema::Validator> = OnceLock::new();
    VALIDATOR.get_or_init(|| {
        let schema: Value =
            serde_json::from_str(SCHEMA).expect("bundled grant credential schema parses");
        jsonschema::options()
            .should_validate_formats(true)
            .build(&schema)
            .expect("bundled grant credential schema compiles")
    })
}

fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn is_lower_hex(text: &str, len: usize) -> bool {
    text.len() == len
        && text
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

fn is_sha256_ref(text: &str) -> bool {
    text.strip_prefix("sha256:")
        .is_some_and(|hex| is_lower_hex(hex, 64))
}

fn is_principal(text: &str) -> bool {
    if text.is_empty() || text.len() > 128 {
        return false;
    }
    let Some((kind, name)) = text.split_once(':') else {
        return false;
    };
    if kind.is_empty() || kind.len() > 32 || name.is_empty() || name.len() > 95 {
        return false;
    }
    let mut kind_bytes = kind.bytes();
    if !kind_bytes.next().is_some_and(|b| b.is_ascii_lowercase()) {
        return false;
    }
    if !kind_bytes
        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'.' | b'_' | b'-'))
    {
        return false;
    }
    name.bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b':' | b'/' | b'-'))
}

pub fn is_human_principal(text: &str) -> bool {
    is_principal(text) && (text.starts_with("operator:") || text.starts_with("human:"))
}

fn parse_json_strict(input: &str, dup_code: &'static str) -> Result<Value, GrantRefusal> {
    json::parse(input).map_err(|_| {
        if serde_json::from_str::<Value>(input).is_ok() {
            GrantRefusal::new(dup_code)
        } else {
            GrantRefusal::new("invalid_json")
        }
    })
}

/// Borrowed fields needed to build the canonical `agentciv-grant-v1` ASCII preimage.
#[derive(Clone, Copy, Debug)]
pub struct GrantPreimageInput<'a> {
    pub credential_version: &'a str,
    pub parent: Option<&'a str>,
    pub grantor: &'a str,
    pub alg: SealAlgorithm,
    pub grantor_key_id: &'a str,
    pub grantee: &'a str,
    pub grantee_key: &'a GrantKey,
    pub seat: &'a [String; 4],
    pub semantics: &'a str,
    pub redelegate_depth: u64,
    pub revocation: &'a GrantRevocationRef,
    pub evidence: &'a str,
    pub accountable_human: &'a [String],
    pub commands: &'a [String],
    pub caveats: &'a GrantCaveats,
}

/// Build the canonical ASCII preimage signed by `alg` / `grantor_key_id`.
///
/// Every field is strictly single-line printable ASCII and every variable-length collection is
/// length-prefixed and sorted lexicographically, preventing concatenation ambiguity without
/// requiring JSON canonicalization.
pub fn build_grant_preimage(input: &GrantPreimageInput<'_>) -> String {
    let mut humans: Vec<&str> = input.accountable_human.iter().map(String::as_str).collect();
    humans.sort_unstable();
    let mut cmds: Vec<&str> = input.commands.iter().map(String::as_str).collect();
    cmds.sort_unstable();

    let mut out = String::new();
    let push = |buf: &mut String, line: &str| {
        buf.push_str(line);
        buf.push('\n');
    };
    push(&mut out, GRANT_PREIMAGE_VERSION);
    push(&mut out, input.credential_version);
    push(&mut out, input.parent.unwrap_or("none"));
    push(&mut out, input.grantor);
    push(&mut out, input.alg.as_str());
    push(&mut out, input.grantor_key_id);
    push(&mut out, input.grantee);
    push(&mut out, input.grantee_key.alg.as_str());
    push(&mut out, &input.grantee_key.key_id);
    for part in input.seat {
        push(&mut out, part);
    }
    push(&mut out, input.semantics);
    push(&mut out, &input.redelegate_depth.to_string());
    push(&mut out, &input.revocation.log);
    push(&mut out, &input.revocation.rid);
    push(&mut out, input.evidence);
    push(&mut out, &humans.len().to_string());
    for human in humans {
        push(&mut out, human);
    }
    push(&mut out, &cmds.len().to_string());
    for cmd in cmds {
        push(&mut out, cmd);
    }
    push(&mut out, &input.caveats.pure.nbf.to_string());
    push(&mut out, &input.caveats.pure.exp.to_string());
    push(&mut out, &input.caveats.pure.world);
    match input.caveats.pure.max_body_bytes {
        Some(limit) => push(&mut out, &limit.to_string()),
        None => push(&mut out, "none"),
    }
    push(&mut out, &input.caveats.conserved.len().to_string());
    for (name, allowance) in &input.caveats.conserved {
        push(
            &mut out,
            &format!("{name}={}:{}", allowance.max, allowance.ledger),
        );
    }
    out
}

pub fn draft_preimage(draft: &GrantDraft, alg: SealAlgorithm, grantor_key_id: &str) -> String {
    build_grant_preimage(&GrantPreimageInput {
        credential_version: &draft.credential_version,
        parent: draft.parent.as_deref(),
        grantor: &draft.grantor,
        alg,
        grantor_key_id,
        grantee: &draft.grantee,
        grantee_key: &draft.grantee_key,
        seat: &draft.seat,
        semantics: &draft.semantics,
        redelegate_depth: draft.redelegate_depth,
        revocation: &draft.revocation,
        evidence: &draft.evidence,
        accountable_human: &draft.accountable_human,
        commands: &draft.scope.commands,
        caveats: &draft.caveats,
    })
}

pub fn grant_preimage(grant: &GrantCredential) -> String {
    build_grant_preimage(&GrantPreimageInput {
        credential_version: &grant.credential_version,
        parent: grant.parent.as_deref(),
        grantor: &grant.grantor,
        alg: grant.alg,
        grantor_key_id: &grant.grantor_key_id,
        grantee: &grant.grantee,
        grantee_key: &grant.grantee_key,
        seat: &grant.seat,
        semantics: &grant.semantics,
        redelegate_depth: grant.redelegate_depth,
        revocation: &grant.revocation,
        evidence: &grant.evidence,
        accountable_human: &grant.accountable_human,
        commands: &grant.scope.commands,
        caveats: &grant.caveats,
    })
}

/// Content identifier of a grant credential: `sha256:` plus hex SHA-256 of its `agentciv-grant-v1`
/// preimage bytes.
pub fn compute_grant_id(preimage: &str) -> String {
    format!("sha256:{}", sha256_hex(preimage.as_bytes()))
}

fn check_key_binding(key: &GrantKey) -> Result<Vec<u8>, GrantRefusal> {
    if !grant_algorithm_allowed(key.alg) {
        return Err(GrantRefusal::new("grant_unknown_algorithm"));
    }
    let pubkey = decode_base64_canonical(&key.pubkey_b64)
        .map_err(|error| GrantRefusal::new(error.code()))?;
    if pubkey.len() != key.alg.pubkey_len() {
        return Err(GrantRefusal::new(SealError::InvalidPubkeyLength.code()));
    }
    if key.key_id != compute_key_id(key.alg, &pubkey) {
        return Err(GrantRefusal::new(SealError::KeyIdMismatch.code()));
    }
    Ok(pubkey)
}

/// Check high-signal domain refusals on raw JSON before running the closed JSON schema so callers
/// receive the specific invariant code (such as `impersonation_not_permitted`,
/// `conserved_caveat_declared_pure`, or `accountable_human_not_human`) instead of a generic schema
/// error.
fn check_semantic_pre_schema(value: &Value) -> Result<(), GrantRefusal> {
    let Some(obj) = value.as_object() else {
        return Err(GrantRefusal::new("invalid_grant_schema"));
    };
    if let Some(version) = obj.get("credential_version").and_then(Value::as_str)
        && version != GRANT_CREDENTIAL_VERSION
    {
        return Err(GrantRefusal::new("unsupported_format"));
    }
    if let Some(semantics) = obj.get("semantics").and_then(Value::as_str)
        && semantics == "impersonation"
    {
        return Err(GrantRefusal::new("impersonation_not_permitted"));
    }
    if let Some(alg) = obj.get("alg").and_then(Value::as_str)
        && !["ed25519", "ml-dsa-65", "ed25519+ml-dsa-65"].contains(&alg)
    {
        return Err(GrantRefusal::new("grant_unknown_algorithm"));
    }
    if let Some(gkey) = obj.get("grantee_key").and_then(Value::as_object)
        && let Some(alg) = gkey.get("alg").and_then(Value::as_str)
        && !["ed25519", "ml-dsa-65", "ed25519+ml-dsa-65"].contains(&alg)
    {
        return Err(GrantRefusal::new("grant_unknown_algorithm"));
    }
    if let Some(humans) = obj.get("accountable_human").and_then(Value::as_array) {
        for raw in humans {
            if let Some(text) = raw.as_str()
                && !is_human_principal(text)
            {
                return Err(GrantRefusal::invariant("accountable_human_not_human", "I4"));
            }
        }
    }
    if let Some(caveats) = obj.get("caveats").and_then(Value::as_object) {
        if let Some(pure) = caveats.get("pure").and_then(Value::as_object) {
            for key in pure.keys() {
                if CONSERVED_CAVEAT_NAMES.contains(&key.as_str()) {
                    return Err(GrantRefusal::invariant(
                        "conserved_caveat_declared_pure",
                        "I6",
                    ));
                }
                if !PURE_CAVEAT_NAMES.contains(&key.as_str()) {
                    return Err(GrantRefusal::new("unknown_caveat"));
                }
            }
        }
        if let Some(conserved) = caveats.get("conserved").and_then(Value::as_object) {
            for (key, allowance) in conserved {
                if !CONSERVED_CAVEAT_NAMES.contains(&key.as_str()) {
                    return Err(GrantRefusal::new("unknown_caveat"));
                }
                if let Some(ledger) = allowance
                    .as_object()
                    .and_then(|item| item.get("ledger"))
                    .and_then(Value::as_str)
                    && ledger != "local"
                {
                    return Err(GrantRefusal::invariant("conserved_ledger_not_local", "I6"));
                }
            }
        }
    }
    Ok(())
}

fn validate_parsed_grant(
    value: &Value,
) -> Result<(GrantCredential, Vec<u8>, Vec<u8>), GrantRefusal> {
    check_semantic_pre_schema(value)?;
    if !validator().is_valid(value) {
        return Err(GrantRefusal::new("invalid_grant_schema"));
    }
    let grant: GrantCredential = serde_json::from_value(value.clone())
        .map_err(|_| GrantRefusal::new("invalid_grant_schema"))?;
    if !grant_algorithm_allowed(grant.alg) {
        return Err(GrantRefusal::new("grant_unknown_algorithm"));
    }
    if grant.caveats.pure.nbf >= grant.caveats.pure.exp {
        return Err(GrantRefusal::new("invalid_window"));
    }
    let grantor_pubkey = decode_base64_canonical(&grant.grantor_pubkey_b64)
        .map_err(|error| GrantRefusal::new(error.code()))?;
    if grantor_pubkey.len() != grant.alg.pubkey_len() {
        return Err(GrantRefusal::new(SealError::InvalidPubkeyLength.code()));
    }
    if grant.grantor_key_id != compute_key_id(grant.alg, &grantor_pubkey) {
        return Err(GrantRefusal::new(SealError::KeyIdMismatch.code()));
    }
    check_key_binding(&grant.grantee_key)?;
    let signature = decode_base64_canonical(&grant.signature_b64)
        .map_err(|error| GrantRefusal::new(error.code()))?;
    if signature.len() != grant.alg.signature_len() {
        return Err(GrantRefusal::new(SealError::InvalidSignatureLength.code()));
    }
    let preimage = grant_preimage(&grant);
    if preimage
        .bytes()
        .any(|b| b != b'\n' && (b.is_ascii_control() || !b.is_ascii()))
    {
        return Err(GrantRefusal::new("invalid_grant_schema"));
    }
    if grant.grant_id != compute_grant_id(&preimage) {
        return Err(GrantRefusal::new("grant_id_mismatch"));
    }
    if grant.grantor == grant.grantee || grant.grantor_key_id == grant.grantee_key.key_id {
        return Err(GrantRefusal::invariant("self_issued", "I5"));
    }
    if grant.seat[2] != grant.grantee {
        return Err(GrantRefusal::new("seat_grantee_mismatch"));
    }
    if grant.seat[1] != grant.caveats.pure.world {
        return Err(GrantRefusal::new("world_caveat_mismatch"));
    }
    Ok((grant, grantor_pubkey, signature))
}

/// Parse and structurally check a single signed grant credential without checking signatures or
/// chain state.
pub fn parse_grant_credential(input: &str) -> Result<GrantCredential, GrantRefusal> {
    if input.len() > MAX_GRANT_BYTES {
        return Err(GrantRefusal::new("grant_too_large"));
    }
    let value = parse_json_strict(input, "grant_duplicate_member")?;
    let (grant, _, _) = validate_parsed_grant(&value)?;
    Ok(grant)
}

struct ParsedLedger {
    operator_key_ids: BTreeSet<String>,
    reservations: BTreeMap<(String, String), (String, u64)>,
    used: BTreeMap<(String, String), u64>,
}

fn parse_ledger(input: &str) -> Result<ParsedLedger, GrantRefusal> {
    if input.len() > MAX_LEDGER_BYTES {
        return Err(GrantRefusal::new("ledger_invalid"));
    }
    let value = parse_json_strict(input, "ledger_invalid")?;
    let ledger: GrantLedger =
        serde_json::from_value(value).map_err(|_| GrantRefusal::new("ledger_invalid"))?;
    if ledger.format != GRANT_LEDGER_VERSION {
        return Err(GrantRefusal::new("unsupported_format"));
    }
    if ledger.operator_key_ids.is_empty() || ledger.operator_key_ids.len() > MAX_OPERATOR_KEYS {
        return Err(GrantRefusal::new("ledger_invalid"));
    }
    let mut operator_key_ids = BTreeSet::new();
    for key_id in &ledger.operator_key_ids {
        if !is_lower_hex(key_id, 64) || !operator_key_ids.insert(key_id.clone()) {
            return Err(GrantRefusal::new("ledger_invalid"));
        }
    }
    if ledger.reservations.len() > MAX_LEDGER_ROWS || ledger.used.len() > MAX_LEDGER_ROWS {
        return Err(GrantRefusal::new("ledger_invalid"));
    }
    let mut reservations = BTreeMap::new();
    for row in &ledger.reservations {
        if !is_sha256_ref(&row.parent)
            || !is_sha256_ref(&row.child)
            || row.parent == row.child
            || !CONSERVED_CAVEAT_NAMES.contains(&row.caveat.as_str())
            || row.amount > MAX_COUNT
        {
            return Err(GrantRefusal::new("ledger_invalid"));
        }
        let slot = (row.child.clone(), row.caveat.clone());
        if reservations
            .insert(slot, (row.parent.clone(), row.amount))
            .is_some()
        {
            return Err(GrantRefusal::new("ledger_invalid"));
        }
    }
    let mut used = BTreeMap::new();
    for row in &ledger.used {
        if !is_sha256_ref(&row.grant)
            || !CONSERVED_CAVEAT_NAMES.contains(&row.caveat.as_str())
            || row.amount > MAX_COUNT
        {
            return Err(GrantRefusal::new("ledger_invalid"));
        }
        let slot = (row.grant.clone(), row.caveat.clone());
        if used.insert(slot, row.amount).is_some() {
            return Err(GrantRefusal::new("ledger_invalid"));
        }
    }
    Ok(ParsedLedger {
        operator_key_ids,
        reservations,
        used,
    })
}

struct ParsedRevocations {
    log: String,
    entries: BTreeMap<String, (i64, &'static str)>,
}

fn parse_reason_code(text: &str) -> Option<&'static str> {
    REASON_CODES.iter().copied().find(|&code| code == text)
}

fn parse_revocations(input: &str) -> Result<ParsedRevocations, GrantRefusal> {
    if input.len() > MAX_REVOCATIONS_BYTES {
        return Err(GrantRefusal::new("revocation_log_invalid"));
    }
    let value = parse_json_strict(input, "revocation_log_invalid")?;
    let revocations: GrantRevocations =
        serde_json::from_value(value).map_err(|_| GrantRefusal::new("revocation_log_invalid"))?;
    if revocations.format != GRANT_REVOCATIONS_VERSION {
        return Err(GrantRefusal::new("unsupported_format"));
    }
    if revocations.log.is_empty()
        || revocations.log.len() > 128
        || revocations.entries.len() > MAX_LEDGER_ROWS
    {
        return Err(GrantRefusal::new("revocation_log_invalid"));
    }
    let mut entries = BTreeMap::new();
    for entry in &revocations.entries {
        let Some(reason) = parse_reason_code(&entry.reason_code) else {
            return Err(GrantRefusal::new("revocation_log_invalid"));
        };
        if !is_sha256_ref(&entry.rid) || !(0..=MAX_TIME).contains(&entry.revoked_at) {
            return Err(GrantRefusal::new("revocation_log_invalid"));
        }
        if entries
            .insert(entry.rid.clone(), (entry.revoked_at, reason))
            .is_some()
        {
            return Err(GrantRefusal::new("revocation_log_invalid"));
        }
    }
    Ok(ParsedRevocations {
        log: revocations.log,
        entries,
    })
}

fn check_link(
    parent: &GrantCredential,
    child: &GrantCredential,
    ledger: &ParsedLedger,
    index: usize,
) -> Result<(), GrantRefusal> {
    if child.parent.as_deref() != Some(parent.grant_id.as_str()) {
        return Err(GrantRefusal::new("chain_broken").at(index));
    }
    if child.grantor != parent.grantee {
        return Err(GrantRefusal::invariant("grantor_is_not_parent_holder", "I5").at(index));
    }
    if child.alg != parent.grantee_key.alg
        || child.grantor_key_id != parent.grantee_key.key_id
        || child.grantor_pubkey_b64 != parent.grantee_key.pubkey_b64
    {
        return Err(GrantRefusal::invariant("grantor_key_mismatch", "I5").at(index));
    }
    if child.redelegate_depth >= parent.redelegate_depth {
        return Err(GrantRefusal::new("redelegation_depth_exceeded").at(index));
    }
    let parent_cmds: BTreeSet<&str> = parent.scope.commands.iter().map(String::as_str).collect();
    if !child
        .scope
        .commands
        .iter()
        .all(|cmd| parent_cmds.contains(cmd.as_str()))
    {
        return Err(GrantRefusal::invariant("scope_widened", "I1").at(index));
    }
    if child.caveats.pure.nbf < parent.caveats.pure.nbf
        || child.caveats.pure.exp > parent.caveats.pure.exp
    {
        return Err(GrantRefusal::invariant("time_window_widened", "I2").at(index));
    }
    if child.caveats.pure.world != parent.caveats.pure.world {
        return Err(GrantRefusal::invariant("pure_caveat_changed", "I3").at(index));
    }
    if let Some(parent_max) = parent.caveats.pure.max_body_bytes {
        match child.caveats.pure.max_body_bytes {
            None => return Err(GrantRefusal::invariant("pure_caveat_dropped", "I3").at(index)),
            Some(child_max) if child_max > parent_max => {
                return Err(GrantRefusal::invariant("pure_caveat_loosened", "I3").at(index));
            }
            Some(_) => {}
        }
    }
    let child_humans: BTreeSet<&str> = child.accountable_human.iter().map(String::as_str).collect();
    if !parent
        .accountable_human
        .iter()
        .all(|human| child_humans.contains(human.as_str()))
    {
        return Err(GrantRefusal::invariant("accountable_human_dropped", "I4").at(index));
    }
    if child.seat[0] != parent.seat[0]
        || child.seat[1] != parent.seat[1]
        || child.seat[3] != parent.seat[3]
    {
        return Err(GrantRefusal::new("seat_outside_parent").at(index));
    }
    for name in parent.caveats.conserved.keys() {
        let Some(child_allowance) = child.caveats.conserved.get(name) else {
            return Err(GrantRefusal::invariant("conserved_caveat_dropped", "I6").at(index));
        };
        let slot = (child.grant_id.clone(), name.clone());
        let Some((res_parent, res_amount)) = ledger.reservations.get(&slot) else {
            return Err(GrantRefusal::invariant("conserved_reservation_missing", "I6").at(index));
        };
        if res_parent != &parent.grant_id {
            return Err(GrantRefusal::invariant("conserved_reservation_missing", "I6").at(index));
        }
        if *res_amount != child_allowance.max {
            return Err(GrantRefusal::invariant("conserved_reservation_mismatch", "I6").at(index));
        }
    }
    Ok(())
}

fn remaining_conserved(
    grant: &GrantCredential,
    ledger: &ParsedLedger,
    index: usize,
) -> Result<BTreeMap<String, u64>, GrantRefusal> {
    let mut remaining = BTreeMap::new();
    for (name, allowance) in &grant.caveats.conserved {
        let mut drawn = ledger
            .used
            .get(&(grant.grant_id.clone(), name.clone()))
            .copied()
            .unwrap_or(0);
        for ((_, caveat), (parent, amount)) in &ledger.reservations {
            if caveat == name && parent == &grant.grant_id {
                drawn = drawn.checked_add(*amount).ok_or_else(|| {
                    GrantRefusal::invariant("conserved_allowance_exceeded", "I6").at(index)
                })?;
            }
        }
        if drawn > allowance.max {
            return Err(GrantRefusal::invariant("conserved_allowance_exceeded", "I6").at(index));
        }
        remaining.insert(name.clone(), allowance.max - drawn);
    }
    Ok(remaining)
}

/// Cryptographically verify a root-first signed grant chain against a local operator-key and
/// reservation ledger, a local forward-only revocation log, host-supplied seat continuity, and
/// evaluation time `now`.
pub fn verify_grant_chain<V: SealVerifier + ?Sized>(
    chain_input: &str,
    ledger_input: &str,
    revocations_input: &str,
    now: i64,
    verifier: &V,
) -> Result<GrantVerificationReport, GrantRefusal> {
    if !(0..=MAX_TIME).contains(&now) {
        return Err(GrantRefusal::new("invalid_evaluation_time"));
    }
    if chain_input.len() > MAX_GRANT_CHAIN_BYTES {
        return Err(GrantRefusal::new("chain_too_large"));
    }
    let chain_value = parse_json_strict(chain_input, "grant_duplicate_member")?;
    let Some(chain_obj) = chain_value.as_object() else {
        return Err(GrantRefusal::new("invalid_chain_schema"));
    };
    if chain_obj.len() != 3
        || !chain_obj.contains_key("format")
        || !chain_obj.contains_key("grants")
        || !chain_obj.contains_key("dispatch")
    {
        return Err(GrantRefusal::new("invalid_chain_schema"));
    }
    if chain_obj.get("format").and_then(Value::as_str) != Some(GRANT_CHAIN_VERSION) {
        return Err(GrantRefusal::new("unsupported_format"));
    }
    let Some(raw_grants) = chain_obj.get("grants").and_then(Value::as_array) else {
        return Err(GrantRefusal::new("invalid_chain_schema"));
    };
    if raw_grants.is_empty() {
        return Err(GrantRefusal::new("chain_empty"));
    }
    if raw_grants.len() > MAX_CHAIN_LEN {
        return Err(GrantRefusal::new("chain_too_long"));
    }

    let dispatch: DispatchRecord = serde_json::from_value(chain_obj["dispatch"].clone())
        .map_err(|_| GrantRefusal::new("invalid_dispatch"))?;
    if !dispatch.seat.iter().all(|part| is_principal(part))
        || !CONTINUITY_VALUES.contains(&dispatch.continuity.as_str())
    {
        return Err(GrantRefusal::new("invalid_dispatch"));
    }

    let mut grants = Vec::with_capacity(raw_grants.len());
    for (index, raw) in raw_grants.iter().enumerate() {
        let (grant, grantor_pubkey, signature) =
            validate_parsed_grant(raw).map_err(|error| error.at(index))?;
        let preimage = grant_preimage(&grant);
        verifier
            .verify(grant.alg, &grantor_pubkey, preimage.as_bytes(), &signature)
            .map_err(|error| GrantRefusal::new(error.code()).at(index))?;
        grants.push(grant);
    }

    let ledger = parse_ledger(ledger_input)?;
    let revocations = parse_revocations(revocations_input)?;

    let root = &grants[0];
    let leaf = &grants[grants.len() - 1];
    if root.parent.is_some() {
        return Err(GrantRefusal::new("root_has_parent").at(0));
    }
    if !ledger.operator_key_ids.contains(&root.grantor_key_id) {
        return Err(GrantRefusal::invariant("root_grantor_not_operator_key", "I5").at(0));
    }
    for index in 1..grants.len() {
        check_link(&grants[index - 1], &grants[index], &ledger, index)?;
    }
    let mut remaining = BTreeMap::new();
    for (index, grant) in grants.iter().enumerate() {
        remaining = remaining_conserved(grant, &ledger, index)?;
    }
    if dispatch.seat != leaf.seat {
        return Err(GrantRefusal::new("seat_mismatch"));
    }
    if dispatch.continuity != "original" {
        return Err(GrantRefusal::new("continuity_not_original"));
    }
    for (index, grant) in grants.iter().enumerate() {
        if grant.revocation.log != revocations.log {
            return Err(GrantRefusal::new("revocation_log_unavailable").at(index));
        }
        if let Some((revoked_at, reason_code)) = revocations.entries.get(&grant.revocation.rid)
            && *revoked_at <= now
        {
            let code = if index + 1 == grants.len() {
                "grant_revoked"
            } else {
                "ancestor_revoked"
            };
            return Err(GrantRefusal::revoked(code, index, reason_code));
        }
    }
    for (index, grant) in grants.iter().enumerate() {
        if now < grant.caveats.pure.nbf {
            return Err(GrantRefusal::new("not_yet_valid").at(index));
        }
        if now >= grant.caveats.pure.exp {
            return Err(GrantRefusal::new("expired").at(index));
        }
    }

    let mut commands = leaf.scope.commands.clone();
    commands.sort();
    let mut accountable_human = leaf.accountable_human.clone();
    accountable_human.sort();
    let root_humans: BTreeSet<&str> = root.accountable_human.iter().map(String::as_str).collect();
    let added_unverified_humans: Vec<String> = accountable_human
        .iter()
        .filter(|human| !root_humans.contains(human.as_str()))
        .cloned()
        .collect();

    Ok(GrantVerificationReport {
        outcome: "accepted".to_owned(),
        code: "ok".to_owned(),
        leaf: leaf.grant_id.clone(),
        links: grants.len(),
        grantee: leaf.grantee.clone(),
        grantee_key_id: leaf.grantee_key.key_id.clone(),
        seat: leaf.seat.clone(),
        commands,
        window: GrantWindow {
            nbf: leaf.caveats.pure.nbf,
            exp: leaf.caveats.pure.exp,
        },
        accountable_human,
        added_unverified_humans,
        remaining,
        reservation: "not_made_by_this_check".to_owned(),
        signatures: "cryptographically_verified".to_owned(),
        authority: "none_created".to_owned(),
        outside_systems: "not_granted".to_owned(),
        pq_seal_feature_enabled: PQ_SEAL_ENABLED,
    })
}

pub fn verify_grant_chain_with_default_verifier(
    chain_input: &str,
    ledger_input: &str,
    revocations_input: &str,
    now: i64,
) -> Result<GrantVerificationReport, GrantRefusal> {
    verify_grant_chain(
        chain_input,
        ledger_input,
        revocations_input,
        now,
        &DefaultSealVerifier,
    )
}

fn sign_draft_struct(
    draft: GrantDraft,
    key: &SealKey,
    randomness: MlDsaRandomness,
) -> Result<IssuedGrant, GrantRefusal> {
    if !grant_algorithm_allowed(key.alg()) {
        return Err(GrantRefusal::new("grant_unknown_algorithm"));
    }
    let preimage = draft_preimage(&draft, key.alg(), key.key_id());
    let grant_id = compute_grant_id(&preimage);
    let sig_bytes = key
        .sign(preimage.as_bytes(), randomness)
        .map_err(|error: IssueError| GrantRefusal::new(error.code()))?;
    let credential = GrantCredential {
        credential_version: draft.credential_version,
        grant_id,
        parent: draft.parent,
        grantor: draft.grantor,
        grantee: draft.grantee,
        grantee_key: draft.grantee_key,
        seat: draft.seat,
        accountable_human: draft.accountable_human,
        semantics: draft.semantics,
        scope: draft.scope,
        caveats: draft.caveats,
        redelegate_depth: draft.redelegate_depth,
        revocation: draft.revocation,
        evidence: draft.evidence,
        alg: key.alg(),
        grantor_key_id: key.key_id().to_owned(),
        grantor_pubkey_b64: encode_base64(key.pubkey()),
        signature_b64: encode_base64(&sig_bytes),
    };
    let mut file = serde_json::to_string_pretty(&credential)
        .map_err(|_| GrantRefusal::new("serialization_failed"))?;
    file.push('\n');
    let value = parse_json_strict(&file, "grant_duplicate_member")?;
    let (checked, grantor_pubkey, signature) = validate_parsed_grant(&value)?;
    let checked_preimage = grant_preimage(&checked);
    DefaultSealVerifier
        .verify(
            checked.alg,
            &grantor_pubkey,
            checked_preimage.as_bytes(),
            &signature,
        )
        .map_err(|_| GrantRefusal::new(IssueError::SelfVerificationFailed.code()))?;
    Ok(IssuedGrant {
        credential: checked,
        file,
        preimage_utf8: checked_preimage,
    })
}

/// Sign one grant draft offline with `key` and self-verify before returning.
pub fn sign_grant(
    draft_input: &str,
    key: &SealKey,
    randomness: MlDsaRandomness,
) -> Result<IssuedGrant, GrantRefusal> {
    if draft_input.len() > MAX_GRANT_BYTES {
        return Err(GrantRefusal::new("grant_too_large"));
    }
    let value = parse_json_strict(draft_input, "grant_duplicate_member")?;
    check_semantic_pre_schema(&value)?;
    let draft: GrantDraft =
        serde_json::from_value(value).map_err(|_| GrantRefusal::new("invalid_grant_schema"))?;
    sign_draft_struct(draft, key, randomness)
}

/// Sign a narrowed child grant extending `chain_input` using the parent leaf holder's `key`,
/// verifying both the parent chain and the extended chain against `ledger_input`,
/// `revocations_input`, and `now` before returning the child.
pub fn narrow_grant(
    chain_input: &str,
    narrow_input: &str,
    key: &SealKey,
    ledger_input: &str,
    revocations_input: &str,
    now: i64,
    randomness: MlDsaRandomness,
) -> Result<IssuedGrant, GrantRefusal> {
    if narrow_input.len() > MAX_GRANT_BYTES {
        return Err(GrantRefusal::new("grant_too_large"));
    }
    verify_grant_chain_with_default_verifier(chain_input, ledger_input, revocations_input, now)?;
    let chain_value = parse_json_strict(chain_input, "grant_duplicate_member")?;
    let chain: GrantChain = serde_json::from_value(chain_value)
        .map_err(|_| GrantRefusal::new("invalid_chain_schema"))?;
    let parent = chain
        .grants
        .last()
        .ok_or_else(|| GrantRefusal::new("chain_empty"))?;
    if key.alg() != parent.grantee_key.alg
        || key.key_id() != parent.grantee_key.key_id
        || encode_base64(key.pubkey()) != parent.grantee_key.pubkey_b64
    {
        return Err(GrantRefusal::invariant("grantor_key_mismatch", "I5"));
    }
    let narrow_value = parse_json_strict(narrow_input, "grant_duplicate_member")?;
    let request: NarrowDraft = serde_json::from_value(narrow_value)
        .map_err(|_| GrantRefusal::new("invalid_narrow_draft"))?;
    let mut humans = parent.accountable_human.clone();
    for extra in &request.extra_accountable_humans {
        if !is_human_principal(extra) {
            return Err(GrantRefusal::invariant("accountable_human_not_human", "I4"));
        }
        if !humans.contains(extra) {
            humans.push(extra.clone());
        }
    }
    let mut conserved = BTreeMap::new();
    for name in parent.caveats.conserved.keys() {
        let max = request.conserved_max.get(name).copied().unwrap_or(0);
        conserved.insert(
            name.clone(),
            ConservedAllowance {
                max,
                ledger: "local".to_owned(),
            },
        );
    }
    for (name, max) in &request.conserved_max {
        if !CONSERVED_CAVEAT_NAMES.contains(&name.as_str()) {
            return Err(GrantRefusal::new("unknown_caveat"));
        }
        conserved
            .entry(name.clone())
            .or_insert_with(|| ConservedAllowance {
                max: *max,
                ledger: "local".to_owned(),
            });
    }
    let draft = GrantDraft {
        credential_version: GRANT_CREDENTIAL_VERSION.to_owned(),
        parent: Some(parent.grant_id.clone()),
        grantor: parent.grantee.clone(),
        grantee: request.dispatch.seat[2].clone(),
        grantee_key: request.grantee_key,
        seat: request.dispatch.seat.clone(),
        accountable_human: humans,
        semantics: "delegation".to_owned(),
        scope: GrantScope {
            commands: request.commands,
        },
        caveats: GrantCaveats {
            pure: PureCaveats {
                nbf: request.nbf.unwrap_or(parent.caveats.pure.nbf),
                exp: request.exp.unwrap_or(parent.caveats.pure.exp),
                world: parent.caveats.pure.world.clone(),
                max_body_bytes: request
                    .max_body_bytes
                    .or(parent.caveats.pure.max_body_bytes),
            },
            conserved,
        },
        redelegate_depth: request.redelegate_depth.unwrap_or(0),
        revocation: GrantRevocationRef {
            log: parent.revocation.log.clone(),
            rid: request.rid,
        },
        evidence: parent.evidence.clone(),
    };
    let issued = sign_draft_struct(draft, key, randomness)?;
    let mut extended_grants = chain.grants;
    extended_grants.push(issued.credential.clone());
    let extended = GrantChain {
        format: GRANT_CHAIN_VERSION.to_owned(),
        grants: extended_grants,
        dispatch: request.dispatch,
    };
    let extended_json =
        serde_json::to_string(&extended).map_err(|_| GrantRefusal::new("serialization_failed"))?;
    verify_grant_chain_with_default_verifier(&extended_json, ledger_input, revocations_input, now)?;
    Ok(issued)
}
