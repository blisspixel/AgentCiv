//! Offline signing of a room key rotation statement (`docs/PEER_LIST.md` section 16) from a
//! local key file.
//!
//! A draft is a rotation document whose newest statement is still collecting signatures: it
//! may have no `signatures` member, or only some of them. Each call adds one signature made
//! with a [`SealKey`], the key file format and signing code that peer lists and archive seals
//! use, and then checks the result with the shared verifier, allowing only the newest
//! statement to be missing signers. A statement is complete once every key of its previous
//! set and every key of its next set has signed. Nothing here fetches a URL.
//!
//! The caller may also commit the newest statement to the room's following key set
//! ([`SignRotationOptions::commitment`], made from public keys only by
//! [`crate::room_key_commitment::commit_to_keys`]). The commitment is part of what every key
//! signs, so it can be added only before the first signature.

use crate::issue::{IssueError, MlDsaRandomness, SealKey};
use crate::json;
use crate::peer_list::PeerListSignature;
use crate::peer_list_issue::{RoomKeyEntry, peer_list_algorithm_allowed};
use crate::renewal::seal_file_sha256;
use crate::room_key_commitment::NextKeyCommitment;
use crate::room_key_rotation::{
    MAX_ROTATIONS_BYTES, RoomKeyRotations, RotationError, RotationOptions, RotationSigner,
    build_rotation_preimage, verify_document,
};
use crate::seal::encode_base64;
use crate::seal_crypto::{DefaultSealVerifier, PQ_SEAL_ENABLED};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::fmt;

/// A failure to sign a rotation statement. Codes are stable snake_case strings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RotationIssueError {
    /// The key's algorithm is not one a room key may use.
    KeyAlgorithmNotAllowed,
    /// The key could not sign.
    Signing(IssueError),
    /// The draft, or the signed result, failed the rotation verifier with this code.
    Rotation(RotationError),
    /// A commitment was requested for a newest statement that already carries another one,
    /// or that already has signatures over content without it.
    CommitmentConflict,
}

impl RotationIssueError {
    pub const fn code(self) -> &'static str {
        match self {
            Self::KeyAlgorithmNotAllowed => "room_key_algorithm_not_allowed",
            Self::Signing(error) => error.code(),
            Self::Rotation(error) => error.code(),
            Self::CommitmentConflict => "rotation_commitment_conflict",
        }
    }
}

impl fmt::Display for RotationIssueError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.code())
    }
}

impl std::error::Error for RotationIssueError {}

/// Caller-supplied signing inputs. None of them is read from the draft.
#[derive(Clone, Copy, Debug, Default)]
pub struct SignRotationOptions<'a> {
    /// A commitment to put on the newest statement before it is signed: a digest of the public
    /// keys the room will rotate to after this statement's next set. When the statement already
    /// carries exactly this commitment, nothing changes.
    pub commitment: Option<&'a NextKeyCommitment>,
    /// Evaluation time in POSIX seconds. A statement issued more than the contract's skew
    /// ahead of it is refused.
    pub now: i64,
    /// Exact bytes of the rotation document last published for the same room. When given, a
    /// shorter chain or a changed earlier statement is refused.
    pub previous: Option<&'a str>,
    /// ML-DSA-65 randomness. Leave as the default (`Hedged`) for real statements.
    pub randomness: MlDsaRandomness,
}

/// The report printed after signing. It holds public values only.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RotationIssueReport {
    pub signed: bool,
    pub world_id: String,
    pub origin: String,
    pub sequence: u64,
    pub previous_key_ids: Vec<String>,
    pub next_key_ids: Vec<String>,
    /// SHA-256 of the newest statement's signed content.
    pub content_sha256: String,
    /// The newest statement's commitment to the following key set, if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next_key_commitment: Option<NextKeyCommitment>,
    /// `satisfied`, `none`, `not_visible`, or `pending`, as the verifier reports it for the
    /// newest statement. `pending` means a committed key has not signed yet, so the commitment
    /// is checked when it does.
    pub prior_commitment: String,
    /// SHA-256 of the exact written file bytes.
    pub file_sha256: String,
    pub signed_with: RotationSigner,
    /// Every signature on the newest statement, in order.
    pub signatures: Vec<RotationSigner>,
    /// Key ids that still have to sign the newest statement. Empty when it is complete.
    pub missing_signers: Vec<String>,
    /// True when every required key has signed; only then may a host serve the file.
    pub complete: bool,
    pub room_key: RoomKeyEntry,
    /// Always true: the written bytes passed the shared verifier before being returned.
    pub self_verified: bool,
    pub rollback_checked: bool,
    pub pq_seal_feature_enabled: bool,
    pub compromise_excluded: bool,
    pub authority_transferred: bool,
}

/// What was signed. `file` holds the exact bytes to write.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SignedRotation {
    pub file: String,
    pub report: RotationIssueReport,
}

/// Add `key`'s signature to the newest statement of `draft` and return the document only if it
/// passes the shared verifier (with that statement allowed to be missing signers).
///
/// Every member is signed exactly as written: nothing is filled in, renumbered, or re-dated.
/// The key must be one of the statement's required signers.
pub fn sign_room_key_rotation(
    draft: &str,
    key: &SealKey,
    options: &SignRotationOptions<'_>,
) -> Result<SignedRotation, RotationIssueError> {
    let refused = RotationIssueError::Rotation;
    if !peer_list_algorithm_allowed(key.alg()) {
        return Err(RotationIssueError::KeyAlgorithmNotAllowed);
    }
    if draft.len() > MAX_ROTATIONS_BYTES {
        return Err(refused(RotationError::TooLarge));
    }
    let mut value = json::parse(draft).map_err(|_| refused(RotationError::InvalidJson))?;
    value
        .get_mut("rotations")
        .and_then(Value::as_array_mut)
        .and_then(|rotations| rotations.last_mut())
        .and_then(Value::as_object_mut)
        .ok_or(refused(RotationError::InvalidSchema))?
        .entry("signatures")
        .or_insert_with(|| Value::Array(Vec::new()));
    let mut document: RoomKeyRotations =
        serde_json::from_value(value).map_err(|_| refused(RotationError::InvalidSchema))?;
    if let Some(commitment) = options.commitment {
        let newest = document
            .rotations
            .last_mut()
            .expect("a draft with a newest statement was required above");
        match &newest.next_key_commitment {
            Some(existing) if existing == commitment => {}
            Some(_) => return Err(RotationIssueError::CommitmentConflict),
            None if !newest.signatures.is_empty() => {
                return Err(RotationIssueError::CommitmentConflict);
            }
            None => newest.next_key_commitment = Some(commitment.clone()),
        }
    }
    let head = document
        .rotations
        .last()
        .expect("a draft with a newest statement was required above");
    if !head.required_signers().iter().any(|id| id == key.key_id()) {
        return Err(refused(RotationError::UnexpectedSigner));
    }
    if head.signatures.iter().any(|sig| sig.key_id == key.key_id()) {
        return Err(refused(RotationError::DuplicateSigner));
    }
    let preimage = build_rotation_preimage(&document, head, key.alg(), key.key_id());
    let signature = key
        .sign(preimage.as_bytes(), options.randomness)
        .map_err(RotationIssueError::Signing)?;
    document
        .rotations
        .last_mut()
        .expect("checked above")
        .signatures
        .push(PeerListSignature {
            alg: key.alg(),
            key_id: key.key_id().to_owned(),
            pubkey_b64: encode_base64(key.pubkey()),
            signature_b64: encode_base64(&signature),
        });
    let mut file = serde_json::to_string_pretty(&document)
        .map_err(|_| refused(RotationError::InvalidSchema))?;
    file.push('\n');
    let (verified, missing) = verify_document(
        &file,
        &RotationOptions {
            now: options.now,
            previous: options.previous,
            ..RotationOptions::default()
        },
        &DefaultSealVerifier,
        true,
    )
    .map_err(refused)?;
    let newest = verified
        .statements
        .last()
        .expect("a verified document has a statement");
    let report = RotationIssueReport {
        signed: true,
        world_id: verified.world_id.clone(),
        origin: verified.origin.clone(),
        sequence: newest.sequence,
        previous_key_ids: newest.previous_key_ids.clone(),
        next_key_ids: newest.next_key_ids.clone(),
        content_sha256: newest.content_sha256.clone(),
        next_key_commitment: newest.next_key_commitment.clone(),
        prior_commitment: newest.prior_commitment.clone(),
        file_sha256: seal_file_sha256(&file),
        signed_with: RotationSigner {
            alg: key.alg(),
            key_id: key.key_id().to_owned(),
        },
        signatures: newest.signers.clone(),
        complete: missing.is_empty(),
        missing_signers: missing,
        room_key: RoomKeyEntry {
            alg: key.alg(),
            public_key_b64: encode_base64(key.pubkey()),
        },
        self_verified: true,
        rollback_checked: verified.rollback_checked,
        pq_seal_feature_enabled: PQ_SEAL_ENABLED,
        compromise_excluded: false,
        authority_transferred: false,
    };
    Ok(SignedRotation { file, report })
}
