//! Offline issuing of a signed peer list (`agentciv-peer-list/0.1-draft`) from a local key file.
//!
//! `docs/PEER_LIST.md` is the contract. A draft is the list without its `signatures` member, or
//! an already signed list that needs one more signature (a rotation cross-signature). This
//! module adds one signature made with a [`SealKey`], the same key file format and signing code
//! that archive seals use, and then checks the complete result with
//! [`verify_peer_list`](crate::peer_list::verify_peer_list), the verifier every reader uses.
//! Nothing is returned unless that check passes.
//!
//! Signing shows only that whoever held the key file signed those entries for that publisher,
//! sequence, and validity window. It does not show that a listed room exists, agreed to be
//! listed, or deserves trust, and it grants no authority. Nothing here fetches a URL, and a list
//! handed to someone cannot be recalled by deleting the key or the local file.

use crate::issue::{IssueError, MlDsaRandomness, SealKey};
use crate::peer_list::{
    MAX_PEER_LIST_BYTES, PeerList, PeerListError, PeerListOptions, PeerListSignature,
    build_peer_list_preimage, verify_peer_list,
};
use crate::seal::{SealAlgorithm, encode_base64};
use crate::seal_crypto::{DefaultSealVerifier, PQ_SEAL_ENABLED};
use crate::{json, renewal::seal_file_sha256};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::fmt;

/// A failure to issue a signed peer list. Codes are stable snake_case strings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PeerListIssueError {
    /// The key's algorithm is not one a peer list signature may carry
    /// (`ed25519+ml-dsa-65`, `ed25519`, or `ml-dsa-65`).
    KeyAlgorithmNotAllowed,
    /// The key could not sign (for example, no randomness for hedged ML-DSA).
    Signing(IssueError),
    /// The draft, or the signed result, failed the peer list verifier with this code.
    List(PeerListError),
}

impl PeerListIssueError {
    pub const fn code(self) -> &'static str {
        match self {
            Self::KeyAlgorithmNotAllowed => "peer_list_key_algorithm_not_allowed",
            Self::Signing(error) => error.code(),
            Self::List(error) => error.code(),
        }
    }
}

impl fmt::Display for PeerListIssueError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.code())
    }
}

impl std::error::Error for PeerListIssueError {}

/// Caller-supplied issuing inputs. None of them is read from the draft.
#[derive(Clone, Copy, Debug, Default)]
pub struct SignPeerListOptions<'a> {
    /// Evaluation time in POSIX seconds. A draft that is expired, or issued more than the
    /// contract's skew ahead of this time, is refused.
    pub now: i64,
    /// Exact bytes of the list last published for the same publisher. When supplied, a lower
    /// sequence, or the same sequence with different content, is refused.
    pub previous: Option<&'a str>,
    /// ML-DSA-65 randomness. Leave as the default (`Hedged`) for real lists.
    pub randomness: MlDsaRandomness,
}

/// One signer of an issued list: public values only.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PeerListSigner {
    pub alg: SealAlgorithm,
    pub key_id: String,
}

/// The public key of the key that signed, in the shape a host's `room_keys` setting takes.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoomKeyEntry {
    pub alg: SealAlgorithm,
    pub public_key_b64: String,
}

/// The report printed after issuing. It holds public values only.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PeerListIssueReport {
    pub issued: bool,
    pub list_version: String,
    pub publisher_world_id: String,
    pub publisher_origin: String,
    pub sequence: u64,
    pub issued_at: String,
    pub not_after: String,
    pub evaluated_at: i64,
    pub entry_count: usize,
    pub peer_origins: Vec<String>,
    /// SHA-256 of the signed content, independent of who signed.
    pub content_sha256: String,
    /// SHA-256 of the exact issued file bytes.
    pub file_sha256: String,
    pub signed_with: PeerListSigner,
    /// Every signature on the issued list, in order, including earlier ones kept from the draft.
    pub signatures: Vec<PeerListSigner>,
    pub room_key: RoomKeyEntry,
    /// Always true: the issued bytes passed `verify_peer_list` before being returned.
    pub self_verified: bool,
    /// True only when the caller supplied the previously published list.
    pub rollback_checked: bool,
    pub pq_seal_feature_enabled: bool,
    pub listing_is_endorsement: bool,
    pub consent_verified: bool,
    pub peers_contacted: bool,
    pub authority_transferred: bool,
}

/// What was issued. `file` holds the exact bytes to write.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SignedPeerList {
    pub file: String,
    pub report: PeerListIssueReport,
}

/// Whether a peer list signature may use `alg`. SLH-DSA seal keys are not peer list keys.
pub const fn peer_list_algorithm_allowed(alg: SealAlgorithm) -> bool {
    matches!(
        alg,
        SealAlgorithm::Ed25519 | SealAlgorithm::MlDsa65 | SealAlgorithm::Ed25519MlDsa65
    )
}

/// Add `key`'s signature to `draft` and return the signed list only if it passes the verifier.
///
/// `draft` is a peer list JSON object with no `signatures` member, or with the signatures it
/// already carries. Every other member is signed exactly as written: nothing is filled in,
/// renumbered, or re-dated. The signature is computed in memory before the full check, and is
/// discarded when that check fails.
pub fn sign_peer_list(
    draft: &str,
    key: &SealKey,
    options: &SignPeerListOptions<'_>,
) -> Result<SignedPeerList, PeerListIssueError> {
    let refused = PeerListIssueError::List;
    if !peer_list_algorithm_allowed(key.alg()) {
        return Err(PeerListIssueError::KeyAlgorithmNotAllowed);
    }
    if draft.len() > MAX_PEER_LIST_BYTES {
        return Err(refused(PeerListError::TooLarge));
    }
    let mut value = json::parse(draft).map_err(|_| refused(PeerListError::InvalidJson))?;
    value
        .as_object_mut()
        .ok_or(refused(PeerListError::InvalidSchema))?
        .entry("signatures")
        .or_insert_with(|| Value::Array(Vec::new()));
    let mut list: PeerList =
        serde_json::from_value(value).map_err(|_| refused(PeerListError::InvalidSchema))?;
    let preimage = build_peer_list_preimage(&list, key.alg(), key.key_id());
    let signature = key
        .sign(preimage.as_bytes(), options.randomness)
        .map_err(PeerListIssueError::Signing)?;
    list.signatures.push(PeerListSignature {
        alg: key.alg(),
        key_id: key.key_id().to_owned(),
        pubkey_b64: encode_base64(key.pubkey()),
        signature_b64: encode_base64(&signature),
    });
    let mut file =
        serde_json::to_string_pretty(&list).map_err(|_| refused(PeerListError::InvalidSchema))?;
    file.push('\n');
    let trusted = [key.key_id().to_owned()];
    let verified = verify_peer_list(
        &file,
        &PeerListOptions {
            now: options.now,
            trusted_key_ids: &trusted,
            previous: options.previous,
            expect_origin: None,
            expect_world_id: None,
        },
        &DefaultSealVerifier,
    )
    .map_err(refused)?;
    let report = PeerListIssueReport {
        issued: true,
        list_version: verified.list_version,
        publisher_world_id: verified.publisher_world_id,
        publisher_origin: verified.publisher_origin,
        sequence: verified.sequence,
        issued_at: verified.issued_at,
        not_after: verified.not_after,
        evaluated_at: verified.evaluated_at,
        entry_count: verified.entry_count,
        peer_origins: verified.peer_origins,
        content_sha256: verified.content_sha256,
        file_sha256: seal_file_sha256(&file),
        signed_with: PeerListSigner {
            alg: key.alg(),
            key_id: key.key_id().to_owned(),
        },
        signatures: verified
            .signatures
            .into_iter()
            .map(|signature| PeerListSigner {
                alg: signature.alg,
                key_id: signature.key_id,
            })
            .collect(),
        room_key: RoomKeyEntry {
            alg: key.alg(),
            public_key_b64: encode_base64(key.pubkey()),
        },
        self_verified: true,
        rollback_checked: verified.rollback_checked,
        pq_seal_feature_enabled: PQ_SEAL_ENABLED,
        listing_is_endorsement: false,
        consent_verified: false,
        peers_contacted: false,
        authority_transferred: false,
    };
    Ok(SignedPeerList { file, report })
}
