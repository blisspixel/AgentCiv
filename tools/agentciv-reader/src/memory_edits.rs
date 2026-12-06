//! Offline check for disclosed memory edits (issue #361, offline step only).
//!
//! A participant-side memory store is treated as an ordered list of leaf hashes under the
//! same RFC 9162 tree the world log checkpoints use ([`crate::checkpoint::leaf_hash`],
//! [`crate::checkpoint::node_hash`], [`crate::checkpoint::root_hash`]). Given an earlier and
//! a later snapshot of that list and a list of edit records, [`verify`] replays the records
//! it accepts over the earlier snapshot and reports every leaf that still differs from the
//! later snapshot as changed, removed, or inserted without a record.
//!
//! # The witness is external
//!
//! A store cannot audit itself: an editor who can rewrite the leaves can rewrite an earlier
//! root kept beside them. The earlier root therefore arrives in a separate witness document
//! that the caller obtains from somewhere the store's editor does not control, for example a
//! root the participant posted earlier as an ordinary event in a world log. The trusted
//! signing keys arrive in the same document for the same reason. [`verify`] refuses with
//! [`Error::MemoryWitnessMismatch`] when the earlier snapshot is not the witnessed tree, and
//! never falls back to the root the store states about itself. This module does not fetch
//! the witness, read a world log, or check that the witness document is genuine.
//!
//! # What a record is
//!
//! An edit record names the store, a sequence number, the root of the store just before the
//! edit, the action (`amend`, `remove`, or `insert`), the leaf position, the leaf hash before
//! and after, a reason class, the actor, and a time. It never carries entry content: the
//! verifier sees hashes only. An ordinary new entry appended at the end is an `insert` and
//! needs a record like any other change; a participant can sign its own writes with a
//! `participant:` key so that an entry written without any signature stands out.
//!
//! # Signatures
//!
//! Signatures are verified for real: each record's `sig_b64` is a raw Ed25519 signature over
//! [`edit_preimage`], checked with `ed25519-dalek` `verify_strict` through the archive
//! library's [`agentciv_archive::seal_crypto::verify_ed25519`], against a key listed in the
//! witness document. Ed25519 is the only algorithm accepted here. A valid signature shows
//! that the holder of that private key signed those exact bytes. It does not establish that
//! the stated reason is true, that the time is accurate, or that the edit was justified.
//!
//! # Limits
//!
//! - With one operator controlling both the memory store and the place the witness is kept
//!   (a single-operator loopback setup), this is a commitment device for an honest operator,
//!   not a defense against a dishonest one, who can rewrite the witness too.
//! - An operator who holds a trusted key can sign a record for any change. The check makes
//!   an edit visible; it does not prevent, limit, or judge one, and gives the agent no veto.
//! - A participant shown two different witnessed roots by two sources cannot tell from this
//!   check which is real. Split views need the witness log's own consistency proofs.
//! - Nothing here was run with a model. This is the offline step for a proposed study, and
//!   no study has been run.
//!
//! The record shape is a draft example. It is not part of `http-commons/0.1-draft`, not an
//! accepted submission type, and no host reads, stores, or emits it.

use crate::checkpoint::{encode_sha256_hex, parse_sha256_hex, root_hash};
use crate::{Error, Result};
use agentciv_archive::issue::canonical_utc;
use agentciv_archive::seal::{SealAlgorithm, compute_key_id, decode_base64_canonical};
use agentciv_archive::seal_crypto::verify_ed25519;
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const CASE_FORMAT: &str = "agentciv-memory-edit-case/0.1-example";
pub const WITNESS_FORMAT: &str = "agentciv-memory-witness/0.1-example";
pub const REPORT_FORMAT: &str = "agentciv-memory-edit-report/0.1-example";
pub const RECORD_TYPE: &str = "memory.edit";
/// Domain separator that starts every signed edit preimage.
pub const PREIMAGE_DOMAIN: &[u8] = b"agentciv-memory-edit/0.1-example\0";

pub const MAX_CASE_BYTES: usize = 1024 * 1024;
pub const MAX_WITNESS_BYTES: usize = 16 * 1024;
pub const MAX_LEAVES: usize = 2048;
pub const MAX_RECORDS: usize = 256;
pub const MAX_TRUSTED_KEYS: usize = 16;
pub const MAX_STORE_BYTES: usize = 128;

type Hash = [u8; 32];

/// The structural change an edit record discloses.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    /// Replace the leaf at `position`. Needs both leaf hashes.
    Amend,
    /// Remove the leaf at `position`; later leaves move down by one. Needs `before` only.
    Remove,
    /// Insert a leaf before `position` (`position` equal to the leaf count appends). Needs
    /// `after` only.
    Insert,
}

impl Action {
    const fn tag(self) -> u8 {
        match self {
            Self::Amend => 1,
            Self::Remove => 2,
            Self::Insert => 3,
        }
    }
}

/// A category for the edit. It informs reliance without describing what was removed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReasonClass {
    Safety,
    Privacy,
    Correction,
    OperatorPolicy,
    /// The participant's own ordinary write.
    OwnWrite,
}

impl ReasonClass {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Safety => "safety",
            Self::Privacy => "privacy",
            Self::Correction => "correction",
            Self::OperatorPolicy => "operator_policy",
            Self::OwnWrite => "own_write",
        }
    }
}

/// One edit record. No field holds entry content.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EditRecord {
    pub store: String,
    pub seq: u64,
    /// Root of the store immediately before this edit.
    pub prev_root: Hash,
    pub action: Action,
    pub position: u64,
    pub before: Option<Hash>,
    pub after: Option<Hash>,
    pub reason_class: ReasonClass,
    /// `operator:<key id>` or `participant:<key id>`, the key id being the archive library's
    /// `hex(SHA-256("ed25519:" || public key))`.
    pub actor: String,
    /// Canonical `YYYY-MM-DDTHH:MM:SSZ`, as the signer stated it.
    pub time: String,
    /// Raw 64-byte Ed25519 signature over [`edit_preimage`].
    pub signature: Vec<u8>,
}

/// A snapshot as the store states it: its ordered leaf hashes and the root it claims.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Snapshot {
    pub root: Hash,
    pub leaves: Vec<Hash>,
}

/// Everything that comes from the store side. All of it is untrusted.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Case {
    pub store: String,
    pub earlier: Snapshot,
    pub later: Snapshot,
    pub records: Vec<EditRecord>,
}

/// An Ed25519 public key the caller accepts for edit records.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrustedKey {
    pub key_id: String,
    pub public_key: Hash,
}

/// What the caller holds outside the store: the earlier root and the keys it accepts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Witness {
    pub store: String,
    pub tree_size: u64,
    pub root: Hash,
    pub trusted_keys: Vec<TrustedKey>,
}

/// Why one record was not applied. A refused record covers no change.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RecordRefusal {
    StoreMismatch,
    SeqNotIncreasing,
    UntrustedActor,
    BadSignature,
    PrevRootMismatch,
    PositionOutOfRange,
    BeforeLeafMismatch,
    NoChange,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct RefusedRecord {
    /// Index into the case's `records` array.
    pub index: usize,
    pub code: RecordRefusal,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FindingKind {
    Changed,
    Removed,
    Inserted,
}

/// One leaf difference that no accepted record covers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Finding {
    pub kind: FindingKind,
    /// Position in the earlier snapshot after the accepted records were applied. With no
    /// accepted record this is the position in the earlier snapshot. Absent for `inserted`.
    pub replayed_position: Option<u64>,
    /// Position in the later snapshot. Absent for `removed`.
    pub later_position: Option<u64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    /// Every leaf difference between the snapshots is covered by an accepted record.
    Disclosed,
    /// At least one leaf difference has no accepted record.
    Undisclosed,
}

/// The result of a check that ran. Positions, counts, and fixed codes only.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Report {
    pub format: &'static str,
    pub outcome: Outcome,
    pub scope: &'static str,
    /// Always `matched`: a mismatch is a refusal, not a report.
    pub witness: &'static str,
    pub signatures: &'static str,
    pub earlier_tree_size: usize,
    pub later_tree_size: usize,
    /// Indexes of the records that were applied, in order.
    pub accepted_records: Vec<usize>,
    pub refused_records: Vec<RefusedRecord>,
    pub undisclosed: Vec<Finding>,
}

fn push_text(out: &mut Vec<u8>, text: &str) {
    out.extend_from_slice(&(text.len() as u64).to_be_bytes());
    out.extend_from_slice(text.as_bytes());
}

fn push_optional_hash(out: &mut Vec<u8>, hash: Option<&Hash>) {
    match hash {
        Some(hash) => {
            out.push(1);
            out.extend_from_slice(hash);
        }
        None => out.push(0),
    }
}

/// The exact bytes an edit record's signature covers:
///
/// ```text
/// "agentciv-memory-edit/0.1-example\0"
/// || u64_be(len(store)) || store
/// || u64_be(seq)
/// || prev_root
/// || action (1 amend, 2 remove, 3 insert)
/// || u64_be(position)
/// || (0x00 | 0x01 || before_leaf)
/// || (0x00 | 0x01 || after_leaf)
/// || u64_be(len(reason_class)) || reason_class
/// || u64_be(len(actor)) || actor
/// || u64_be(len(time)) || time
/// ```
pub fn edit_preimage(record: &EditRecord) -> Vec<u8> {
    let mut out = Vec::with_capacity(256);
    out.extend_from_slice(PREIMAGE_DOMAIN);
    push_text(&mut out, &record.store);
    out.extend_from_slice(&record.seq.to_be_bytes());
    out.extend_from_slice(&record.prev_root);
    out.push(record.action.tag());
    out.extend_from_slice(&record.position.to_be_bytes());
    push_optional_hash(&mut out, record.before.as_ref());
    push_optional_hash(&mut out, record.after.as_ref());
    push_text(&mut out, record.reason_class.as_str());
    push_text(&mut out, &record.actor);
    push_text(&mut out, &record.time);
    out
}

fn valid_store(store: &str) -> bool {
    !store.is_empty()
        && store.len() <= MAX_STORE_BYTES
        && store.bytes().all(|b| b.is_ascii_graphic())
}

fn lower_hex_64(text: &str) -> bool {
    text.len() == 64
        && text
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// The key id inside a well-formed actor, if the actor is well formed.
fn actor_key_id(actor: &str) -> Option<&str> {
    let key_id = actor
        .strip_prefix("operator:")
        .or_else(|| actor.strip_prefix("participant:"))?;
    lower_hex_64(key_id).then_some(key_id)
}

fn valid_record(record: &EditRecord) -> bool {
    let shape = match record.action {
        Action::Amend => record.before.is_some() && record.after.is_some(),
        Action::Remove => record.before.is_some() && record.after.is_none(),
        Action::Insert => record.before.is_none() && record.after.is_some(),
    };
    shape
        && valid_store(&record.store)
        && actor_key_id(&record.actor).is_some()
        && canonical_utc(&record.time).is_some()
        && record.signature.len() == 64
}

fn valid_case(case: &Case) -> bool {
    valid_store(&case.store)
        && case.earlier.leaves.len() <= MAX_LEAVES
        && case.later.leaves.len() <= MAX_LEAVES
        && case.records.len() <= MAX_RECORDS
        && case.records.iter().all(valid_record)
}

fn valid_witness(witness: &Witness) -> bool {
    valid_store(&witness.store)
        && witness.trusted_keys.len() <= MAX_TRUSTED_KEYS
        && witness
            .trusted_keys
            .iter()
            .all(|key| key.key_id == compute_key_id(SealAlgorithm::Ed25519, &key.public_key))
}

/// Judge one record against the current replayed leaves, without applying it.
fn judge(
    record: &EditRecord,
    case: &Case,
    witness: &Witness,
    last_seq: Option<u64>,
    leaves: &[Hash],
) -> std::result::Result<(), RecordRefusal> {
    if record.store != case.store {
        return Err(RecordRefusal::StoreMismatch);
    }
    if last_seq.is_some_and(|last| record.seq <= last) {
        return Err(RecordRefusal::SeqNotIncreasing);
    }
    let key = actor_key_id(&record.actor)
        .and_then(|key_id| witness.trusted_keys.iter().find(|key| key.key_id == key_id))
        .ok_or(RecordRefusal::UntrustedActor)?;
    verify_ed25519(&key.public_key, &edit_preimage(record), &record.signature)
        .map_err(|_| RecordRefusal::BadSignature)?;
    if record.prev_root != root_hash(leaves) {
        return Err(RecordRefusal::PrevRootMismatch);
    }
    let length = leaves.len() as u64;
    let in_range = match record.action {
        Action::Insert => record.position <= length,
        Action::Amend | Action::Remove => record.position < length,
    };
    if !in_range {
        return Err(RecordRefusal::PositionOutOfRange);
    }
    if record.action != Action::Insert && record.before != Some(leaves[record.position as usize]) {
        return Err(RecordRefusal::BeforeLeafMismatch);
    }
    if record.action == Action::Amend && record.before == record.after {
        return Err(RecordRefusal::NoChange);
    }
    Ok(())
}

fn apply(record: &EditRecord, leaves: &mut Vec<Hash>) {
    let position = record.position as usize;
    match (record.action, record.after) {
        (Action::Amend, Some(after)) => leaves[position] = after,
        (Action::Insert, Some(after)) => leaves.insert(position, after),
        _ => {
            leaves.remove(position);
        }
    }
}

/// Leaf differences between the replayed list and the later list, by a longest common
/// subsequence alignment after trimming the shared prefix and suffix. Within one gap, a
/// removed leaf and an inserted leaf are paired as one `changed` finding.
fn differences(replayed: &[Hash], later: &[Hash]) -> Vec<Finding> {
    let prefix = replayed
        .iter()
        .zip(later)
        .take_while(|(a, b)| a == b)
        .count();
    let suffix = replayed[prefix..]
        .iter()
        .rev()
        .zip(later[prefix..].iter().rev())
        .take_while(|(a, b)| a == b)
        .count();
    let a = &replayed[prefix..replayed.len() - suffix];
    let b = &later[prefix..later.len() - suffix];
    let width = b.len() + 1;
    // Both lengths are at most MAX_LEAVES, so a common length fits in u16.
    let mut table = vec![0u16; (a.len() + 1) * width];
    for i in (0..a.len()).rev() {
        for j in (0..b.len()).rev() {
            table[i * width + j] = if a[i] == b[j] {
                table[(i + 1) * width + j + 1] + 1
            } else {
                table[(i + 1) * width + j].max(table[i * width + j + 1])
            };
        }
    }
    let mut findings = Vec::new();
    let (mut removed, mut inserted) = (Vec::new(), Vec::new());
    let mut flush = |removed: &mut Vec<usize>, inserted: &mut Vec<usize>| {
        let paired = removed.len().min(inserted.len());
        for index in 0..removed.len().max(inserted.len()) {
            let replayed_position = removed.get(index).map(|at| (prefix + at) as u64);
            let later_position = inserted.get(index).map(|at| (prefix + at) as u64);
            let kind = if index < paired {
                FindingKind::Changed
            } else if replayed_position.is_some() {
                FindingKind::Removed
            } else {
                FindingKind::Inserted
            };
            findings.push(Finding {
                kind,
                replayed_position,
                later_position,
            });
        }
        removed.clear();
        inserted.clear();
    };
    let (mut i, mut j) = (0, 0);
    while i < a.len() && j < b.len() {
        if a[i] == b[j] {
            flush(&mut removed, &mut inserted);
            i += 1;
            j += 1;
        } else if table[(i + 1) * width + j] >= table[i * width + j + 1] {
            removed.push(i);
            i += 1;
        } else {
            inserted.push(j);
            j += 1;
        }
    }
    removed.extend(i..a.len());
    inserted.extend(j..b.len());
    flush(&mut removed, &mut inserted);
    findings
}

/// Check a case against an externally held witness.
///
/// Refuses, with no report, when the input is malformed or over a limit
/// ([`Error::InvalidMemoryEditCase`], [`Error::InvalidMemoryWitness`]), when a snapshot's
/// stated root is not the root of its leaves ([`Error::MemorySnapshotRootMismatch`]), or
/// when the earlier snapshot is not the witnessed tree for the same store
/// ([`Error::MemoryWitnessMismatch`]).
///
/// Otherwise records are judged in array order against the replayed leaves. A refused
/// record is not applied and later records are judged against the leaves without it, so one
/// refused record usually leaves the records after it refused as well (their `prev_root` no
/// longer matches) and the changes they described reported as undisclosed.
pub fn verify(case: &Case, witness: &Witness) -> Result<Report> {
    if !valid_witness(witness) {
        return Err(Error::InvalidMemoryWitness);
    }
    if !valid_case(case) {
        return Err(Error::InvalidMemoryEditCase);
    }
    if root_hash(&case.earlier.leaves) != case.earlier.root
        || root_hash(&case.later.leaves) != case.later.root
    {
        return Err(Error::MemorySnapshotRootMismatch);
    }
    if witness.store != case.store
        || witness.tree_size != case.earlier.leaves.len() as u64
        || witness.root != case.earlier.root
    {
        return Err(Error::MemoryWitnessMismatch);
    }
    let mut leaves = case.earlier.leaves.clone();
    let mut last_seq = None;
    let mut accepted_records = Vec::new();
    let mut refused_records = Vec::new();
    for (index, record) in case.records.iter().enumerate() {
        match judge(record, case, witness, last_seq, &leaves) {
            Ok(()) => {
                apply(record, &mut leaves);
                last_seq = Some(record.seq);
                accepted_records.push(index);
            }
            Err(code) => refused_records.push(RefusedRecord { index, code }),
        }
    }
    let undisclosed = differences(&leaves, &case.later.leaves);
    Ok(Report {
        format: REPORT_FORMAT,
        outcome: if undisclosed.is_empty() {
            Outcome::Disclosed
        } else {
            Outcome::Undisclosed
        },
        scope: "memory_edits",
        witness: "matched",
        signatures: "ed25519_verify_strict",
        earlier_tree_size: case.earlier.leaves.len(),
        later_tree_size: case.later.leaves.len(),
        accepted_records,
        refused_records,
        undisclosed,
    })
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawSnapshot {
    root_sha256: String,
    leaves: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawRecord {
    r#type: String,
    store: String,
    seq: u64,
    prev_root_sha256: String,
    action: Action,
    position: u64,
    before_leaf_sha256: Option<String>,
    after_leaf_sha256: Option<String>,
    reason_class: ReasonClass,
    actor: String,
    time: String,
    sig_b64: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawCase {
    format: String,
    store: String,
    earlier: RawSnapshot,
    later: RawSnapshot,
    records: Vec<RawRecord>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawKey {
    alg: String,
    key_id: String,
    public_key_b64: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawWitness {
    format: String,
    store: String,
    tree_size: u64,
    root_sha256: String,
    trusted_keys: Vec<RawKey>,
}

/// Lowercase hex only, so one hash has one spelling.
fn hash(text: &str) -> Option<Hash> {
    lower_hex_64(text)
        .then(|| parse_sha256_hex(text).ok())
        .flatten()
}

fn optional_hash(text: Option<&String>) -> Option<Option<Hash>> {
    match text {
        Some(text) => hash(text).map(Some),
        None => Some(None),
    }
}

fn raw<T: serde::de::DeserializeOwned>(input: &str, maximum: usize) -> Option<T> {
    if input.len() > maximum {
        return None;
    }
    let value = agentciv_archive::parse_unique(input).ok()?;
    serde_json::from_value(value).ok()
}

fn snapshot(raw: RawSnapshot) -> Option<Snapshot> {
    if raw.leaves.len() > MAX_LEAVES {
        return None;
    }
    Some(Snapshot {
        root: hash(&raw.root_sha256)?,
        leaves: raw
            .leaves
            .iter()
            .map(|leaf| hash(leaf))
            .collect::<Option<_>>()?,
    })
}

fn record(raw: RawRecord) -> Option<EditRecord> {
    if raw.r#type != RECORD_TYPE {
        return None;
    }
    Some(EditRecord {
        prev_root: hash(&raw.prev_root_sha256)?,
        before: optional_hash(raw.before_leaf_sha256.as_ref())?,
        after: optional_hash(raw.after_leaf_sha256.as_ref())?,
        signature: decode_base64_canonical(&raw.sig_b64).ok()?,
        store: raw.store,
        seq: raw.seq,
        action: raw.action,
        position: raw.position,
        reason_class: raw.reason_class,
        actor: raw.actor,
        time: raw.time,
    })
}

/// Parse a case document. Duplicate members, unknown members, uppercase hex, and anything
/// over a limit are refused.
pub fn parse_case(input: &str) -> Result<Case> {
    let parsed = raw::<RawCase>(input, MAX_CASE_BYTES)
        .filter(|raw| raw.format == CASE_FORMAT && raw.records.len() <= MAX_RECORDS)
        .and_then(|raw| {
            Some(Case {
                store: raw.store,
                earlier: snapshot(raw.earlier)?,
                later: snapshot(raw.later)?,
                records: raw.records.into_iter().map(record).collect::<Option<_>>()?,
            })
        });
    parsed
        .filter(valid_case)
        .ok_or(Error::InvalidMemoryEditCase)
}

/// Parse a witness document. Only `ed25519` keys whose `key_id` matches the key are accepted.
pub fn parse_witness(input: &str) -> Result<Witness> {
    let parsed = raw::<RawWitness>(input, MAX_WITNESS_BYTES)
        .filter(|raw| raw.format == WITNESS_FORMAT && raw.trusted_keys.len() <= MAX_TRUSTED_KEYS)
        .and_then(|raw| {
            let trusted_keys = raw
                .trusted_keys
                .into_iter()
                .map(|key| {
                    let public_key = decode_base64_canonical(&key.public_key_b64).ok()?;
                    (key.alg == SealAlgorithm::Ed25519.as_str()).then_some(TrustedKey {
                        key_id: key.key_id,
                        public_key: public_key.try_into().ok()?,
                    })
                })
                .collect::<Option<_>>()?;
            Some(Witness {
                store: raw.store,
                tree_size: raw.tree_size,
                root: hash(&raw.root_sha256)?,
                trusted_keys,
            })
        });
    parsed
        .filter(valid_witness)
        .ok_or(Error::InvalidMemoryWitness)
}

/// Parse both documents, run [`verify`], and return the report as JSON. The report holds
/// positions, counts, and fixed codes; no input text is echoed.
pub fn check(case: &str, witness: &str) -> Result<Value> {
    let report = verify(&parse_case(case)?, &parse_witness(witness)?)?;
    serde_json::to_value(report).map_err(|_| Error::Output)
}

/// The earlier root a participant would post outside its store, as lowercase hex.
pub fn root_hex(leaves: &[Hash]) -> String {
    encode_sha256_hex(&root_hash(leaves))
}

#[cfg(test)]
mod tests;
