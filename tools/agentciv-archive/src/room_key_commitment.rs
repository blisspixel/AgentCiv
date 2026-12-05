//! Pre-rotation commitments for room key rotation statements (`docs/PEER_LIST.md` section 16).
//!
//! A statement may carry `next_key_commitment`: a digest of the key set the room will rotate to
//! after the set this statement introduces. The committed keys can stay offline and unrevealed
//! until that rotation. The next statement is then valid only if its `next_key_ids` are exactly
//! the committed keys, so a thief who holds only the current keys cannot rotate the room to
//! keys of their choosing.
//!
//! The digest covers the canonical public key set, not the key ids, so a commitment made with
//! SHA3-256 does not rest on SHA-256. It is a hash, so it does not depend on the signature
//! algorithm of the committed keys staying unbroken while they are unrevealed.

use crate::seal::{SealAlgorithm, SealError, compute_key_id, decode_base64_canonical};
use serde::{Deserialize, Serialize};

/// First line of a commitment preimage.
pub const COMMITMENT_PREIMAGE_VERSION: &str = "agentciv-room-key-commitment-v1";
/// Most keys a committed set holds, as for `next_key_ids`.
pub const MAX_COMMITTED_KEYS: usize = 4;

/// A digest algorithm a commitment may name. Only these two are defined.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum CommitmentDigest {
    #[serde(rename = "sha256")]
    Sha256,
    #[serde(rename = "sha3-256")]
    Sha3_256,
}

impl CommitmentDigest {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Sha256 => "sha256",
            Self::Sha3_256 => "sha3-256",
        }
    }

    /// The algorithm with this contract name, if it is one.
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "sha256" => Some(Self::Sha256),
            "sha3-256" => Some(Self::Sha3_256),
            _ => None,
        }
    }

    /// Lowercase hex of this algorithm's digest of `bytes`.
    pub fn hex(self, bytes: &[u8]) -> String {
        let digest: Vec<u8> = match self {
            Self::Sha256 => <sha2::Sha256 as sha2::Digest>::digest(bytes).to_vec(),
            Self::Sha3_256 => <sha3::Sha3_256 as sha3::Digest>::digest(bytes).to_vec(),
        };
        digest.iter().map(|byte| format!("{byte:02x}")).collect()
    }
}

/// The `next_key_commitment` member of a statement.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NextKeyCommitment {
    pub digest_alg: CommitmentDigest,
    /// How many keys the committed set holds.
    pub key_count: u64,
    /// Lowercase hex digest of the commitment preimage.
    pub digest_hex: String,
}

/// One public key of a committed set: the form of a world descriptor's `room_keys` entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommittedKey {
    pub alg: SealAlgorithm,
    /// Canonical standard base64 of the raw public key.
    pub public_key_b64: String,
}

impl CommittedKey {
    /// The key id of this public key, after checking its encoding and length.
    pub fn key_id(&self) -> Result<String, SealError> {
        let raw = decode_base64_canonical(&self.public_key_b64)?;
        if raw.len() != self.alg.pubkey_len() {
            return Err(SealError::InvalidPubkeyLength);
        }
        Ok(compute_key_id(self.alg, &raw))
    }
}

fn push_line(output: &mut String, line: &str) {
    output.push_str(line);
    output.push('\n');
}

/// The exact UTF-8 bytes a commitment digests: LF-terminated lines
/// `agentciv-room-key-commitment-v1`, the digest algorithm, `world_id`, `origin`, the key count
/// in decimal, then one `<alg> <public_key_b64>` line per key in increasing key id order.
///
/// Each key's id must already be known to match its public key; `keys` pairs them.
pub fn commitment_preimage(
    digest_alg: CommitmentDigest,
    world_id: &str,
    origin: &str,
    keys: &[(String, CommittedKey)],
) -> String {
    let mut sorted: Vec<&(String, CommittedKey)> = keys.iter().collect();
    sorted.sort_by(|left, right| left.0.cmp(&right.0));
    let mut output = String::new();
    for line in [
        COMMITMENT_PREIMAGE_VERSION,
        digest_alg.as_str(),
        world_id,
        origin,
        &keys.len().to_string(),
    ] {
        push_line(&mut output, line);
    }
    for (_, key) in sorted {
        push_line(
            &mut output,
            &format!("{} {}", key.alg.as_str(), key.public_key_b64),
        );
    }
    output
}

/// Commit to `keys` for this world and origin. Every key's encoding and length is checked, and
/// a repeated key, an empty set, or more than four keys is refused with `None`.
pub fn commit_to_keys(
    digest_alg: CommitmentDigest,
    world_id: &str,
    origin: &str,
    keys: &[CommittedKey],
) -> Option<NextKeyCommitment> {
    if keys.is_empty() || keys.len() > MAX_COMMITTED_KEYS {
        return None;
    }
    let mut identified: Vec<(String, CommittedKey)> = Vec::new();
    for key in keys {
        let key_id = key.key_id().ok()?;
        if identified.iter().any(|(id, _)| *id == key_id) {
            return None;
        }
        identified.push((key_id, key.clone()));
    }
    let preimage = commitment_preimage(digest_alg, world_id, origin, &identified);
    Some(NextKeyCommitment {
        digest_alg,
        key_count: identified.len() as u64,
        digest_hex: digest_alg.hex(preimage.as_bytes()),
    })
}
