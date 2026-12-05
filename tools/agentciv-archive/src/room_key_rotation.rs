//! Offline verifier for draft room key rotation statements
//! (`agentciv-room-key-rotations/0.1-draft`).
//!
//! `docs/PEER_LIST.md` section 16 and `schemas/room-key-rotations.schema.json` are the contract;
//! this module is one reader of it. A rotation statement says: "every holder of the key set
//! `previous_key_ids` and every holder of the key set `next_key_ids`, for this world and
//! origin, signed that the room's discovery keys move from the first set to the second." A
//! document holds a gapless chain of them. A reader that pinned a key in an earlier set can
//! move its pin to the newest set by verification alone.
//!
//! A verified chain shows only that those keys signed those statements. It does not show who
//! operates the room, and it cannot tell a rotation by the operator from one by a thief who
//! holds every key of an earlier set (the contract states this). Nothing here fetches a URL.
//!
//! A statement may also commit to the key set after the one it introduces (pre-rotation,
//! [`crate::room_key_commitment`]). Once a chain carries a commitment, each later statement
//! must move to exactly the committed keys and carry a commitment of its own, so a thief who
//! holds only the current keys cannot rotate the room to keys of their choosing.

use crate::peer_list::{PeerListSignature, check_origin};
use crate::room_key_commitment::{CommittedKey, NextKeyCommitment, commitment_preimage};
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

pub const ROTATIONS_VERSION: &str = "agentciv-room-key-rotations/0.1-draft";
pub const ROTATION_PREIMAGE_VERSION: &str = "agentciv-room-key-rotation-v1";
/// First preimage line of a statement that carries `next_key_commitment`.
pub const COMMITTED_ROTATION_PREIMAGE_VERSION: &str = "agentciv-room-key-rotation-v2";
pub const ROTATIONS_CONTENT_TRUST: &str = "untrusted_room_key_statement";
/// Largest accepted document, in bytes, including insignificant whitespace.
pub const MAX_ROTATIONS_BYTES: usize = 256 * 1024;
/// Most statements one document carries.
pub const MAX_ROTATIONS: usize = 16;
/// How far a statement's `issued_at` may lie ahead of the verifier's clock.
pub const ROTATION_FUTURE_SKEW_SECONDS: i64 = 300;
/// Most pinned or current key ids a caller may supply.
pub const MAX_ROTATION_CALLER_KEY_IDS: usize = 16;

const SCHEMA: &str = include_str!("../../../schemas/room-key-rotations.schema.json");

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RotationError {
    TooLarge,
    InvalidJson,
    InvalidSchema,
    InvalidTimestamp,
    NonCanonicalOrigin,
    SequenceGap,
    OutOfOrder,
    WithoutChange,
    ChainBreak,
    CommitmentDropped,
    CommitmentSizeMismatch,
    DuplicateSigner,
    UnexpectedSigner,
    MissingSignature,
    PublisherMismatch,
    PublisherWorldMismatch,
    Signature(SealError),
    CommitmentMismatch,
    HeadMismatch,
    UntrustedSigner,
    InvalidPrevious,
    PreviousPublisherMismatch,
    Rollback,
    SequenceReused,
    NotYetValid,
}

impl RotationError {
    pub const fn code(self) -> &'static str {
        match self {
            Self::TooLarge => "room_key_rotations_too_large",
            Self::InvalidJson => "invalid_json",
            Self::InvalidSchema => "invalid_room_key_rotations_schema",
            Self::InvalidTimestamp => "invalid_timestamp",
            Self::NonCanonicalOrigin => "non_canonical_origin",
            Self::SequenceGap => "rotation_sequence_gap",
            Self::OutOfOrder => "rotation_out_of_order",
            Self::WithoutChange => "rotation_without_change",
            Self::ChainBreak => "rotation_chain_break",
            Self::CommitmentDropped => "rotation_commitment_dropped",
            Self::CommitmentSizeMismatch => "rotation_commitment_size_mismatch",
            Self::CommitmentMismatch => "rotation_commitment_mismatch",
            Self::DuplicateSigner => "duplicate_signer",
            Self::UnexpectedSigner => "unexpected_signer",
            Self::MissingSignature => "missing_rotation_signature",
            Self::PublisherMismatch => "publisher_mismatch",
            Self::PublisherWorldMismatch => "publisher_world_mismatch",
            Self::Signature(error) => error.code(),
            Self::HeadMismatch => "rotation_head_mismatch",
            Self::UntrustedSigner => "untrusted_signer",
            Self::InvalidPrevious => "invalid_previous_rotations",
            Self::PreviousPublisherMismatch => "previous_publisher_mismatch",
            Self::Rollback => "rotation_rollback",
            Self::SequenceReused => "rotation_sequence_reused",
            Self::NotYetValid => "not_yet_valid",
        }
    }
}

impl fmt::Display for RotationError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.code())
    }
}

impl std::error::Error for RotationError {}

/// One signed statement: the room's discovery keys move from `previous_key_ids` to
/// `next_key_ids`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RoomKeyRotation {
    pub sequence: u64,
    pub issued_at: String,
    pub previous_key_ids: Vec<String>,
    pub next_key_ids: Vec<String>,
    /// Optional pre-rotation commitment to the key set after `next_key_ids`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next_key_commitment: Option<NextKeyCommitment>,
    pub signatures: Vec<PeerListSignature>,
}

impl RoomKeyRotation {
    /// Every key that must sign: the previous set, then any next key not already in it.
    pub fn required_signers(&self) -> Vec<String> {
        let mut required = self.previous_key_ids.clone();
        for key_id in &self.next_key_ids {
            if !required.contains(key_id) {
                required.push(key_id.clone());
            }
        }
        required
    }
}

/// A room's chain of rotation statements.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RoomKeyRotations {
    pub rotations_version: String,
    pub content_trust: String,
    pub outside_systems: String,
    pub world_id: String,
    pub origin: String,
    pub rotations: Vec<RoomKeyRotation>,
}

/// Caller-supplied verification inputs. None of them is read from the document itself.
#[derive(Clone, Debug, Default)]
pub struct RotationOptions<'a> {
    /// Evaluation time in POSIX seconds.
    pub now: i64,
    /// Key ids the caller already pins for this room. Empty means no pin was supplied.
    pub trusted_key_ids: &'a [String],
    /// The room's current key ids (a host's configured room keys, or the descriptor's
    /// `room_keys` a reader fetched). When supplied, the newest statement's `next_key_ids`
    /// must be exactly this set.
    pub current_key_ids: Option<&'a [String]>,
    /// Exact bytes of the document this caller last accepted from the same room.
    pub previous: Option<&'a str>,
    /// Origin the caller fetched the document from or expects.
    pub expect_origin: Option<&'a str>,
    /// World id the caller expects.
    pub expect_world_id: Option<&'a str>,
}

/// One signer of one statement: public values only.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RotationSigner {
    pub alg: SealAlgorithm,
    pub key_id: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RotationStatementReport {
    pub sequence: u64,
    pub issued_at: String,
    pub previous_key_ids: Vec<String>,
    pub next_key_ids: Vec<String>,
    /// SHA-256 of the statement's signed content, independent of who signed.
    pub content_sha256: String,
    pub signers: Vec<RotationSigner>,
    /// The statement's own commitment to the key set after its `next_key_ids`, if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next_key_commitment: Option<NextKeyCommitment>,
    /// What this statement's `next_key_ids` were held to: `satisfied` (the statement before it
    /// committed to exactly these keys), `none` (the statement before it carries no
    /// commitment, or this is sequence 1), `not_visible` (the statement before it is neither in
    /// this document nor in the caller's previous one, so a commitment it may carry was not
    /// checked), or `pending` (only while signing: a committed key has not signed yet).
    pub prior_commitment: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RotationReport {
    pub valid: bool,
    pub rotations_version: String,
    pub world_id: String,
    pub origin: String,
    pub evaluated_at: i64,
    pub first_sequence: u64,
    pub last_sequence: u64,
    /// The newest key set: the newest statement's `next_key_ids`.
    pub head_key_ids: Vec<String>,
    /// `committed` when the newest statement commits to the room's next key set, else `none`.
    pub prerotation: String,
    /// How many statements were held to an earlier commitment and satisfied it.
    pub commitments_satisfied: u64,
    pub statements: Vec<RotationStatementReport>,
    /// With pins: the sequence after which a pinned key is in the room's key set (one less
    /// than the first statement's sequence when a pin is only in its `previous_key_ids`).
    /// Statements after it are the ones that move the caller's pin.
    pub anchor_sequence: Option<u64>,
    /// True only when the caller supplied pinned key ids and one of them is in the chain.
    pub signer_pinned: bool,
    /// True only when the caller supplied the room's current key ids.
    pub head_checked: bool,
    /// True only when the caller supplied a previously accepted document.
    pub rollback_checked: bool,
    pub pq_seal_feature_enabled: bool,
    pub verification_scope: String,
    /// Always false: a rotation by a thief holding every key of an earlier set verifies too.
    pub compromise_excluded: bool,
    pub authority_transferred: bool,
}

// Inlined into the calling crate for the same reason as the peer list validator.
#[inline]
fn validator() -> &'static jsonschema::Validator {
    static VALIDATOR: OnceLock<jsonschema::Validator> = OnceLock::new();
    VALIDATOR.get_or_init(|| {
        let schema: Value =
            serde_json::from_str(SCHEMA).expect("bundled room key rotation schema parses");
        jsonschema::options()
            .should_validate_formats(true)
            .build(&schema)
            .expect("bundled room key rotation schema compiles")
    })
}

fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn parse_time(text: &str) -> Result<i64, RotationError> {
    timestamp::parse_utc_seconds(text).ok_or(RotationError::InvalidTimestamp)
}

fn set(ids: &[String]) -> BTreeSet<&str> {
    ids.iter().map(String::as_str).collect()
}

/// Check one statement's signer set. With `allow_incomplete`, required signers may be
/// missing (a statement still being signed); an extra or repeated signer never is allowed.
fn check_signers(rotation: &RoomKeyRotation, allow_incomplete: bool) -> Result<(), RotationError> {
    let required = rotation.required_signers();
    let mut seen = BTreeSet::new();
    for signature in &rotation.signatures {
        if !seen.insert(signature.key_id.as_str()) {
            return Err(RotationError::DuplicateSigner);
        }
        if !required.contains(&signature.key_id) {
            return Err(RotationError::UnexpectedSigner);
        }
    }
    if !allow_incomplete && seen.len() != required.len() {
        return Err(RotationError::MissingSignature);
    }
    Ok(())
}

/// A statement must change the key set, with one exception: a statement that keeps its set
/// and adds a commitment, when the statement before it (if known) carries none. That is how a
/// room that has not rotated yet commits to its next keys. Once committed, a statement that
/// keeps the set could only replace the commitment, which is what pre-rotation forbids.
fn check_change(
    before: Option<&RoomKeyRotation>,
    rotation: &RoomKeyRotation,
) -> Result<(), RotationError> {
    let unchanged = set(&rotation.previous_key_ids) == set(&rotation.next_key_ids);
    let commits_first = rotation.next_key_commitment.is_some()
        && before.is_none_or(|before| before.next_key_commitment.is_none());
    if unchanged && !commits_first {
        return Err(RotationError::WithoutChange);
    }
    Ok(())
}

/// The checks of a commitment that need no key: once `before` commits, `rotation` carries a
/// commitment too, and its next set has the committed size.
fn check_commitment_shape(
    before: &RoomKeyRotation,
    rotation: &RoomKeyRotation,
) -> Result<(), RotationError> {
    let Some(commitment) = &before.next_key_commitment else {
        return Ok(());
    };
    if rotation.next_key_commitment.is_none() {
        return Err(RotationError::CommitmentDropped);
    }
    if commitment.key_count != rotation.next_key_ids.len() as u64 {
        return Err(RotationError::CommitmentSizeMismatch);
    }
    Ok(())
}

/// Whether `rotation`'s next set is the set `commitment` names. `None` when a key of that set
/// has not signed yet, so its public key is not known (a statement still being signed).
fn commitment_satisfied(
    document: &RoomKeyRotations,
    commitment: &NextKeyCommitment,
    rotation: &RoomKeyRotation,
) -> Option<bool> {
    let mut keys = Vec::new();
    for key_id in &rotation.next_key_ids {
        let signature = rotation
            .signatures
            .iter()
            .find(|signature| &signature.key_id == key_id)?;
        keys.push((
            key_id.clone(),
            CommittedKey {
                alg: signature.alg,
                public_key_b64: signature.pubkey_b64.clone(),
            },
        ));
    }
    let preimage = commitment_preimage(
        commitment.digest_alg,
        &document.world_id,
        &document.origin,
        &keys,
    );
    Some(commitment.digest_alg.hex(preimage.as_bytes()) == commitment.digest_hex)
}

/// Hold `rotation` to the commitment of `before`, the statement just before it. Returns the
/// statement's `prior_commitment` word.
fn check_prior_commitment(
    document: &RoomKeyRotations,
    before: &RoomKeyRotation,
    rotation: &RoomKeyRotation,
) -> Result<&'static str, RotationError> {
    let Some(commitment) = &before.next_key_commitment else {
        return Ok("none");
    };
    match commitment_satisfied(document, commitment, rotation) {
        Some(true) => Ok("satisfied"),
        Some(false) => Err(RotationError::CommitmentMismatch),
        None => Ok("pending"),
    }
}

fn parse_document(
    input: &str,
    allow_incomplete_last: bool,
) -> Result<RoomKeyRotations, RotationError> {
    if input.len() > MAX_ROTATIONS_BYTES {
        return Err(RotationError::TooLarge);
    }
    let value = json::parse(input).map_err(|_| RotationError::InvalidJson)?;
    if !validator().is_valid(&value) {
        return Err(RotationError::InvalidSchema);
    }
    let document: RoomKeyRotations =
        serde_json::from_value(value).map_err(|_| RotationError::InvalidSchema)?;
    check_origin(&document.origin).map_err(|_| RotationError::NonCanonicalOrigin)?;
    let last = document.rotations.len() - 1;
    let mut earlier: Option<(&RoomKeyRotation, i64)> = None;
    for (index, rotation) in document.rotations.iter().enumerate() {
        let issued_at = parse_time(&rotation.issued_at)?;
        if let Some((before, before_issued)) = earlier {
            if before.sequence.checked_add(1) != Some(rotation.sequence) {
                return Err(RotationError::SequenceGap);
            }
            if issued_at <= before_issued {
                return Err(RotationError::OutOfOrder);
            }
        }
        check_change(earlier.map(|(before, _)| before), rotation)?;
        if let Some((before, _)) = earlier {
            if set(&before.next_key_ids) != set(&rotation.previous_key_ids) {
                return Err(RotationError::ChainBreak);
            }
            check_commitment_shape(before, rotation)?;
        }
        check_signers(rotation, allow_incomplete_last && index == last)?;
        earlier = Some((rotation, issued_at));
    }
    Ok(document)
}

/// Parse a document and apply every check that needs neither a clock nor a key: byte cap,
/// duplicate members, schema, origin rules, sequence and time order, chain links, and each
/// statement's signer set.
#[inline]
pub fn parse_room_key_rotations(input: &str) -> Result<RoomKeyRotations, RotationError> {
    parse_document(input, false)
}

fn push_line(output: &mut String, line: &str) {
    output.push_str(line);
    output.push('\n');
}

/// The signed content of one statement shared by every signature on it: every preimage line
/// except the final `<alg>` and `<key_id>` lines.
pub fn rotation_content(document: &RoomKeyRotations, rotation: &RoomKeyRotation) -> String {
    let mut output = String::new();
    let domain = if rotation.next_key_commitment.is_some() {
        COMMITTED_ROTATION_PREIMAGE_VERSION
    } else {
        ROTATION_PREIMAGE_VERSION
    };
    for line in [
        domain,
        &document.rotations_version,
        &document.content_trust,
        &document.outside_systems,
        &document.world_id,
        &document.origin,
        &rotation.sequence.to_string(),
        &rotation.issued_at,
        &rotation.previous_key_ids.join(","),
        &rotation.next_key_ids.join(","),
    ] {
        push_line(&mut output, line);
    }
    if let Some(commitment) = &rotation.next_key_commitment {
        push_line(&mut output, commitment.digest_alg.as_str());
        push_line(&mut output, &commitment.key_count.to_string());
        push_line(&mut output, &commitment.digest_hex);
    }
    output
}

/// SHA-256 of [`rotation_content`].
pub fn rotation_content_sha256(document: &RoomKeyRotations, rotation: &RoomKeyRotation) -> String {
    sha256_hex(rotation_content(document, rotation).as_bytes())
}

/// The exact UTF-8 bytes one signature covers: the content followed by `<alg>\n<key_id>\n`.
pub fn build_rotation_preimage(
    document: &RoomKeyRotations,
    rotation: &RoomKeyRotation,
    alg: SealAlgorithm,
    key_id: &str,
) -> String {
    let mut preimage = rotation_content(document, rotation);
    push_line(&mut preimage, alg.as_str());
    push_line(&mut preimage, key_id);
    preimage
}

fn verify_signature<V: SealVerifier + ?Sized>(
    document: &RoomKeyRotations,
    rotation: &RoomKeyRotation,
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
    let preimage = build_rotation_preimage(document, rotation, signature.alg, &signature.key_id);
    verifier.verify(signature.alg, &pubkey, preimage.as_bytes(), &bytes)
}

/// The latest position in the chain whose key set holds a pinned key: 0 for the first
/// statement's `previous_key_ids`, `k` for statement `k`'s `next_key_ids` (1-based).
fn anchor(document: &RoomKeyRotations, pins: &[String]) -> Option<usize> {
    let pinned = |ids: &[String]| ids.iter().any(|id| pins.contains(id));
    let rotations = &document.rotations;
    (1..=rotations.len())
        .rev()
        .find(|&position| pinned(&rotations[position - 1].next_key_ids))
        .or_else(|| pinned(&rotations[0].previous_key_ids).then_some(0))
}

/// The checks shared by [`verify_room_key_rotations`] and the signing command, which allows
/// the newest statement to be missing signers it has not collected yet. Returns the report
/// and the newest statement's missing signers.
pub(crate) fn verify_document<V: SealVerifier + ?Sized>(
    input: &str,
    options: &RotationOptions<'_>,
    verifier: &V,
    allow_incomplete_last: bool,
) -> Result<(RotationReport, Vec<String>), RotationError> {
    let document = parse_document(input, allow_incomplete_last)?;
    if options
        .expect_origin
        .is_some_and(|origin| origin != document.origin)
    {
        return Err(RotationError::PublisherMismatch);
    }
    if options
        .expect_world_id
        .is_some_and(|world| world != document.world_id)
    {
        return Err(RotationError::PublisherWorldMismatch);
    }
    for rotation in &document.rotations {
        for signature in &rotation.signatures {
            verify_signature(&document, rotation, signature, verifier)
                .map_err(RotationError::Signature)?;
        }
    }
    let first_sequence = document.rotations[0].sequence;
    let mut prior: Vec<&'static str> = vec![if first_sequence == 1 {
        "none"
    } else {
        "not_visible"
    }];
    for pair in document.rotations.windows(2) {
        prior.push(check_prior_commitment(&document, &pair[0], &pair[1])?);
    }
    let head = document
        .rotations
        .last()
        .expect("the schema requires one statement");
    if options
        .current_key_ids
        .is_some_and(|current| set(current) != set(&head.next_key_ids))
    {
        return Err(RotationError::HeadMismatch);
    }
    let anchor_sequence = if options.trusted_key_ids.is_empty() {
        None
    } else {
        let position =
            anchor(&document, options.trusted_key_ids).ok_or(RotationError::UntrustedSigner)?;
        Some(first_sequence - 1 + position as u64)
    };
    if let Some(previous) = options.previous {
        let previous =
            parse_room_key_rotations(previous).map_err(|_| RotationError::InvalidPrevious)?;
        if previous.origin != document.origin || previous.world_id != document.world_id {
            return Err(RotationError::PreviousPublisherMismatch);
        }
        let previous_head = previous
            .rotations
            .last()
            .expect("the schema requires one statement");
        let previous_last = previous_head.sequence;
        if head.sequence < previous_last {
            return Err(RotationError::Rollback);
        }
        // A caller that kept a committing statement must see the statement after it. A document
        // that starts past that statement would leave the commitment unchecked, so whoever holds
        // only the current keys could skip a sequence number and rotate to keys of their choice.
        if previous_head.next_key_commitment.is_some()
            && previous_last
                .checked_add(1)
                .is_some_and(|next| first_sequence > next)
        {
            return Err(RotationError::SequenceGap);
        }
        for earlier in &previous.rotations {
            let same = document
                .rotations
                .iter()
                .find(|rotation| rotation.sequence == earlier.sequence);
            if same.is_some_and(|rotation| {
                rotation_content_sha256(&document, rotation)
                    != rotation_content_sha256(&previous, earlier)
            }) {
                return Err(RotationError::SequenceReused);
            }
        }
        // The statement just before this document's first one, when the caller kept it: the
        // operator may have dropped it since, but its commitment still binds.
        if let Some(before) = previous
            .rotations
            .iter()
            .find(|earlier| earlier.sequence.checked_add(1) == Some(first_sequence))
        {
            let first = &document.rotations[0];
            check_change(Some(before), first)?;
            if set(&before.next_key_ids) != set(&first.previous_key_ids) {
                return Err(RotationError::ChainBreak);
            }
            check_commitment_shape(before, first)?;
            prior[0] = check_prior_commitment(&document, before, first)?;
        }
    }
    if options.now < parse_time(&head.issued_at)? - ROTATION_FUTURE_SKEW_SECONDS {
        return Err(RotationError::NotYetValid);
    }
    let missing: Vec<String> = head
        .required_signers()
        .into_iter()
        .filter(|id| !head.signatures.iter().any(|sig| &sig.key_id == id))
        .collect();
    let report = RotationReport {
        valid: missing.is_empty(),
        rotations_version: document.rotations_version.clone(),
        world_id: document.world_id.clone(),
        origin: document.origin.clone(),
        evaluated_at: options.now,
        first_sequence,
        last_sequence: head.sequence,
        head_key_ids: head.next_key_ids.clone(),
        prerotation: if head.next_key_commitment.is_some() {
            "committed"
        } else {
            "none"
        }
        .to_owned(),
        commitments_satisfied: prior.iter().filter(|word| **word == "satisfied").count() as u64,
        statements: document
            .rotations
            .iter()
            .zip(&prior)
            .map(|(rotation, prior)| RotationStatementReport {
                sequence: rotation.sequence,
                issued_at: rotation.issued_at.clone(),
                previous_key_ids: rotation.previous_key_ids.clone(),
                next_key_ids: rotation.next_key_ids.clone(),
                content_sha256: rotation_content_sha256(&document, rotation),
                signers: rotation
                    .signatures
                    .iter()
                    .map(|sig| RotationSigner {
                        alg: sig.alg,
                        key_id: sig.key_id.clone(),
                    })
                    .collect(),
                next_key_commitment: rotation.next_key_commitment.clone(),
                prior_commitment: (*prior).to_owned(),
            })
            .collect(),
        anchor_sequence,
        signer_pinned: anchor_sequence.is_some(),
        head_checked: options.current_key_ids.is_some(),
        rollback_checked: options.previous.is_some(),
        pq_seal_feature_enabled: crate::PQ_SEAL_ENABLED,
        verification_scope: "rotation_chain_signatures_and_rollback".to_owned(),
        compromise_excluded: false,
        authority_transferred: false,
    };
    Ok((report, missing))
}

/// Verify a rotation document in the order `docs/PEER_LIST.md` section 16 fixes: structure and
/// chain links, binding, every signature, the current key set, pins, rollback against a
/// previously accepted document, then the clock.
///
/// This is the one Rust implementation of those checks in this workspace; the archive tool,
/// the Rust loopback host, the conformance runner, and the reader call it with their own
/// signature backends.
pub fn verify_room_key_rotations<V: SealVerifier + ?Sized>(
    input: &str,
    options: &RotationOptions<'_>,
    verifier: &V,
) -> Result<RotationReport, RotationError> {
    verify_document(input, options, verifier, false).map(|(report, _)| report)
}

/// [`verify_room_key_rotations`] for bytes as read from a file or a response body. The byte
/// cap is checked before anything else, and bytes that are not UTF-8 are `invalid_json`.
pub fn verify_room_key_rotations_bytes<V: SealVerifier + ?Sized>(
    input: &[u8],
    options: &RotationOptions<'_>,
    verifier: &V,
) -> Result<RotationReport, RotationError> {
    if input.len() > MAX_ROTATIONS_BYTES {
        return Err(RotationError::TooLarge);
    }
    let text = std::str::from_utf8(input).map_err(|_| RotationError::InvalidJson)?;
    verify_room_key_rotations(text, options, verifier)
}

/// [`verify_room_key_rotations`] with this library's own signature verifiers.
pub fn verify_room_key_rotations_with_default_verifier(
    input: &str,
    options: &RotationOptions<'_>,
) -> Result<RotationReport, RotationError> {
    verify_room_key_rotations(input, options, &crate::DefaultSealVerifier)
}
