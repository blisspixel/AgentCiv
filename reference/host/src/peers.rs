//! Optional `discovery.peers`: serving one operator-signed peer list (`docs/PEER_LIST.md`).
//!
//! The operator signs the list offline (`agentciv-archive sign-peer-list`); this host holds only
//! the signed file and the room's public keys, never a private key. At startup the file is
//! checked in the order the contract fixes: byte cap, duplicate members, schema, validity
//! window, origins, entries, signers, publisher binding, every signature, at least one signer
//! among the configured room keys, then freshness. A list that fails any check stops startup
//! with a fixed diagnostic. A list that expires while the host runs is no longer served or
//! advertised.
//!
//! The checks themselves are `agentciv-archive`'s `peer_list::verify_peer_list`, the one
//! implementation in this workspace, which the archive tool and the conformance runner also
//! call. This host supplies only the signature backend: its own Ed25519, ML-DSA-65, and
//! composite verifiers, the ones signed requests use, gated by the startup self-test. The
//! archive library's opt-in `pq-seal` feature is therefore not needed here and is not enabled.
//!
//! Serving a list is a statement by the holder of the room key, not endorsement of a listed
//! room, and it grants nothing. The host fetches no listed URL and contacts no other room.

use std::collections::BTreeSet;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use agentciv_archive::peer_list::{PeerListError, PeerListOptions, verify_peer_list_bytes};
use agentciv_archive::referral::{MAX_REFERRAL_BYTES, ReferralOptions, verify_referral};
use agentciv_archive::referral_revocation::{
    MAX_REVOCATION_BYTES, RevocationOptions, verify_referral_revocation,
};
use agentciv_archive::room_key_rotation::{
    MAX_ROTATIONS_BYTES, RotationError, RotationOptions, verify_room_key_rotations_bytes,
};
use agentciv_archive::seal::{SealAlgorithm, SealError, SealVerifier};
use agentciv_archive::timestamp::parse_utc_seconds;
use axum::body::Bytes;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::signature::{self, SignatureAlg};
use crate::store::RotationLink;

/// Path of the served list on the discovery origin.
pub const PEERS_PATH: &str = "/.well-known/agentciv-peers.json";
/// Path of the served room key rotation statements on the discovery origin.
pub const ROOM_KEYS_PATH: &str = "/.well-known/agentciv-room-keys.json";
/// Path of an optional operator-signed peer referral served on loopback discovery.
pub const REFERRAL_PATH: &str = "/.well-known/agentciv-referral.json";
/// Path of an optional operator-signed peer referral revocation list.
pub const REFERRAL_REVOCATIONS_PATH: &str = "/.well-known/agentciv-referral-revocations.json";
pub use agentciv_archive::peer_list::MAX_PEER_LIST_BYTES;
/// Most room keys a world publishes: the current key plus overlapping rotation.
pub const MAX_ROOM_KEYS: usize = 4;
/// Longest `Cache-Control: max-age` sent with a list; it is never past `not_after`.
pub const MAX_CACHE_SECONDS: i64 = 3600;

/// A room public key the operator configured. It verifies discovery statements only and is
/// never accepted as a request signing key.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RoomKey {
    pub alg: SignatureAlg,
    pub public_key: Vec<u8>,
}

impl RoomKey {
    pub fn key_id(&self) -> String {
        signature::key_id(self.alg, &self.public_key)
    }

    /// The descriptor's `room_keys` entry.
    pub fn descriptor(&self) -> Value {
        json!({
            "alg": self.alg.as_str(),
            "key_id": self.key_id(),
            "public_key_b64": signature::b64_encode(&self.public_key)
        })
    }
}

/// The room's stated wish about being named in other rooms' lists. It is a request that
/// compliant signers honor, not something this host can enforce.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ReferralPreference {
    ListingWelcome,
    NotWanted,
}

impl ReferralPreference {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::ListingWelcome => "listing_welcome",
            Self::NotWanted => "not_wanted",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        [Self::ListingWelcome, Self::NotWanted]
            .into_iter()
            .find(|preference| preference.as_str() == value)
    }
}

/// Optional discovery settings. The default publishes nothing.
#[derive(Clone, Debug, Default)]
pub struct DiscoveryConfig {
    /// A signed peer list file. Needs at least one room key.
    pub peers_path: Option<PathBuf>,
    /// The room's public keys, at most [`MAX_ROOM_KEYS`].
    pub room_keys: Vec<RoomKey>,
    /// A signed room key rotation document whose newest key set is `room_keys`. It is the
    /// operator's record of the room's earlier key sets. Needs at least one room key.
    pub room_key_rotations_path: Option<PathBuf>,
    pub referral_preference: Option<ReferralPreference>,
    /// Answer `/.well-known/webfinger` for this world's origin and id (`discovery.webfinger`).
    pub webfinger: bool,
    /// Optional operator-signed peer referral served read-only at [`REFERRAL_PATH`].
    /// Needs at least one room key; expires at `expires_at`.
    pub referral_path: Option<PathBuf>,
    /// Optional operator-signed referral revocation list served read-only at
    /// [`REFERRAL_REVOCATIONS_PATH`]. Needs at least one room key; expires after `not_after`.
    pub referral_revocations_path: Option<PathBuf>,
}

/// Seconds since the Unix epoch. Tests replace it to move time.
pub type Clock = Arc<dyn Fn() -> i64 + Send + Sync>;

/// The system clock. A clock that cannot be read counts as the far future, so a list is
/// treated as expired, never as fresh.
pub fn system_clock() -> Clock {
    Arc::new(|| {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .ok()
            .and_then(|elapsed| i64::try_from(elapsed.as_secs()).ok())
            .unwrap_or(i64::MAX)
    })
}

/// What the host expects of its own list. None of it is read from the list itself.
#[derive(Clone, Copy, Debug, Default)]
pub struct Expectation<'a> {
    /// Evaluation time in POSIX seconds.
    pub now: i64,
    /// The publishing world's id. The host always supplies its own.
    pub world_id: Option<&'a str>,
    /// The publishing origin. The host always supplies its advertised origin.
    pub origin: Option<&'a str>,
    /// Key ids of which at least one must have signed. The host supplies its room keys.
    pub trusted_key_ids: &'a [String],
    /// Algorithms this process may not rely on (a failed startup self-test).
    pub unavailable: &'a [SignatureAlg],
}

/// Facts about a list that passed every check.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Verified {
    pub sequence: u64,
    /// Last second the list is valid, as POSIX seconds.
    pub not_after: i64,
    /// SHA-256 of the signed content, independent of who signed.
    pub content_sha256: String,
}

/// The host's signature backend for the shared list verifier: the verifiers signed requests
/// use, minus any algorithm whose startup self-test failed.
struct HostVerifier<'a> {
    unavailable: &'a [SignatureAlg],
}

impl SealVerifier for HostVerifier<'_> {
    fn verify(
        &self,
        alg: SealAlgorithm,
        pubkey: &[u8],
        preimage: &[u8],
        signature: &[u8],
    ) -> Result<(), SealError> {
        let alg = SignatureAlg::parse(alg.as_str())
            .filter(|alg| !self.unavailable.contains(alg))
            .ok_or(SealError::UnsupportedAlgorithm)?;
        // Only a lone Ed25519 key reports that it does not decode; a composite never names the
        // failing component.
        if alg == SignatureAlg::Ed25519 && !signature::public_key_is_valid(alg, pubkey) {
            return Err(SealError::MalformedPublicKey);
        }
        if signature::verify_raw(alg, pubkey, signature, preimage) {
            Ok(())
        } else {
            Err(SealError::CryptographicVerificationFailed)
        }
    }
}

/// Verify a peer list with the shared verifier, in the contract's order. The host keeps no
/// earlier list, so the contract's rollback step, which compares against one, is a reader's
/// check and is not requested here.
pub fn verify(bytes: &[u8], expected: &Expectation<'_>) -> Result<Verified, PeerListError> {
    let report = verify_peer_list_bytes(
        bytes,
        &PeerListOptions {
            now: expected.now,
            trusted_key_ids: expected.trusted_key_ids,
            previous: None,
            expect_origin: expected.origin,
            expect_world_id: expected.world_id,
        },
        &HostVerifier {
            unavailable: expected.unavailable,
        },
    )?;
    Ok(Verified {
        sequence: report.sequence,
        not_after: parse_utc_seconds(&report.not_after).ok_or(PeerListError::InvalidTimestamp)?,
        content_sha256: report.content_sha256,
    })
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// A verified list held in memory: the operator file's exact bytes and when they stop being
/// served.
#[derive(Debug)]
pub struct ServedPeers {
    pub bytes: Bytes,
    /// Quoted SHA-256 of the file bytes.
    pub etag: String,
    pub not_after: i64,
    expiry_logged: AtomicBool,
}

impl ServedPeers {
    /// Read and verify the operator's file. The diagnostics are fixed strings.
    pub fn load(path: &Path, expected: &Expectation<'_>) -> Result<Self, String> {
        let mut bytes = Vec::new();
        fs::File::open(path)
            .and_then(|file| {
                file.take(u64::try_from(MAX_PEER_LIST_BYTES).unwrap_or(u64::MAX) + 1)
                    .read_to_end(&mut bytes)
            })
            .map_err(|_| "peer list file could not be read".to_owned())?;
        let verified = verify(&bytes, expected)
            .map_err(|refusal| format!("peer list refused: {}", refusal.code()))?;
        Ok(Self {
            etag: format!("\"{}\"", hex(&Sha256::digest(&bytes))),
            bytes: Bytes::from(bytes),
            not_after: verified.not_after,
            expiry_logged: AtomicBool::new(false),
        })
    }

    /// Seconds the list stays valid at `now`, or `None` once `not_after` has passed. The
    /// first expired reading writes one log line.
    pub fn remaining(&self, now: i64) -> Option<i64> {
        let remaining = self.not_after.saturating_sub(now);
        if remaining >= 0 {
            return Some(remaining);
        }
        if !self.expiry_logged.swap(true, Ordering::Relaxed) {
            eprintln!(
                "peer list expired; discovery.peers is withdrawn until a restart with a current list"
            );
        }
        None
    }
}

/// What the host expects of its own rotation document. None of it is read from the document.
#[derive(Clone, Copy, Debug, Default)]
pub struct RotationExpectation<'a> {
    /// Evaluation time in POSIX seconds.
    pub now: i64,
    pub world_id: &'a str,
    pub origin: &'a str,
    /// The configured room key ids: the newest statement must move to exactly this set.
    pub current_key_ids: &'a [String],
    /// Algorithms this process may not rely on (a failed startup self-test).
    pub unavailable: &'a [SignatureAlg],
}

/// Verify a rotation document with the shared verifier, as the host checks its own: bound to
/// its world and origin, ending at its configured room keys, and not dated in the future. The
/// host pins nothing and keeps no earlier document; pins and rollback are a reader's checks.
/// Returns the verified statements, oldest first, as a `room_key.changed` event cites them.
pub fn verify_rotations(
    bytes: &[u8],
    expected: &RotationExpectation<'_>,
) -> Result<Vec<RotationLink>, RotationError> {
    verify_room_key_rotations_bytes(
        bytes,
        &RotationOptions {
            now: expected.now,
            trusted_key_ids: &[],
            current_key_ids: Some(expected.current_key_ids),
            previous: None,
            expect_origin: Some(expected.origin),
            expect_world_id: Some(expected.world_id),
        },
        &HostVerifier {
            unavailable: expected.unavailable,
        },
    )
    .map(|report| {
        report
            .statements
            .into_iter()
            .map(|statement| {
                let ordered = |mut ids: Vec<String>| {
                    ids.sort_unstable();
                    ids
                };
                RotationLink {
                    sequence: statement.sequence,
                    previous_key_ids: ordered(statement.previous_key_ids),
                    next_key_ids: ordered(statement.next_key_ids),
                    content_sha256: statement.content_sha256,
                }
            })
            .collect()
    })
}

/// A verified rotation document held in memory: the operator file's exact bytes. It has no
/// expiry: a rotation stays a record of what the keys signed.
#[derive(Debug)]
pub struct ServedRotations {
    pub bytes: Bytes,
    /// Quoted SHA-256 of the file bytes.
    pub etag: String,
    /// The verified statements, oldest first; the last one ends at the configured room keys.
    pub links: Vec<RotationLink>,
}

impl ServedRotations {
    /// Read and verify the operator's file. The diagnostics are fixed strings.
    pub fn load(path: &Path, expected: &RotationExpectation<'_>) -> Result<Self, String> {
        let mut bytes = Vec::new();
        fs::File::open(path)
            .and_then(|file| {
                file.take(u64::try_from(MAX_ROTATIONS_BYTES).unwrap_or(u64::MAX) + 1)
                    .read_to_end(&mut bytes)
            })
            .map_err(|_| "room key rotations file could not be read".to_owned())?;
        let links = verify_rotations(&bytes, expected)
            .map_err(|refusal| format!("room key rotations refused: {}", refusal.code()))?;
        Ok(Self {
            etag: format!("\"{}\"", hex(&Sha256::digest(&bytes))),
            bytes: Bytes::from(bytes),
            links,
        })
    }
}

/// A verified signed referral held in memory until `expires_at` (exclusive).
#[derive(Debug)]
pub struct ServedReferral {
    pub bytes: Bytes,
    pub etag: String,
    pub expires_at: i64,
}

impl ServedReferral {
    pub fn load(path: &Path, expected: &Expectation<'_>) -> Result<Self, String> {
        let mut bytes = Vec::new();
        fs::File::open(path)
            .and_then(|file| {
                file.take(u64::try_from(MAX_REFERRAL_BYTES).unwrap_or(u64::MAX) + 1)
                    .read_to_end(&mut bytes)
            })
            .map_err(|_| "referral file could not be read".to_owned())?;
        let text = std::str::from_utf8(&bytes)
            .map_err(|_| "referral file is not valid UTF-8".to_owned())?;
        let parsed = agentciv_archive::referral::parse_referral(text)
            .map_err(|refusal| format!("referral refused: {}", refusal.code()))?;
        let audiences: Vec<String> = parsed.audience.into_iter().collect();
        let report = verify_referral(
            text,
            &ReferralOptions {
                now: expected.now,
                trusted_key_ids: expected.trusted_key_ids,
                audiences: &audiences,
                require_audience: false,
                seen: None,
                revocations: None,
            },
            &HostVerifier {
                unavailable: expected.unavailable,
            },
        )
        .map_err(|refusal| format!("referral refused: {}", refusal.code()))?;
        let expires_at = parse_utc_seconds(&report.expires_at)
            .ok_or_else(|| "referral refused: invalid_timestamp".to_owned())?;
        Ok(Self {
            etag: format!("\"{}\"", hex(&Sha256::digest(&bytes))),
            bytes: Bytes::from(bytes),
            expires_at,
        })
    }

    /// Remaining seconds before `expires_at` (exclusive), or `None` once expired.
    pub fn remaining(&self, now: i64) -> Option<i64> {
        let remaining = self.expires_at.saturating_sub(now);
        (remaining > 0).then_some(remaining)
    }
}

/// A verified signed referral revocation list held in memory until `not_after` (inclusive).
#[derive(Debug)]
pub struct ServedReferralRevocations {
    pub bytes: Bytes,
    pub etag: String,
    pub not_after: i64,
}

impl ServedReferralRevocations {
    pub fn load(path: &Path, expected: &Expectation<'_>) -> Result<Self, String> {
        let mut bytes = Vec::new();
        fs::File::open(path)
            .and_then(|file| {
                file.take(u64::try_from(MAX_REVOCATION_BYTES).unwrap_or(u64::MAX) + 1)
                    .read_to_end(&mut bytes)
            })
            .map_err(|_| "referral revocations file could not be read".to_owned())?;
        let text = std::str::from_utf8(&bytes)
            .map_err(|_| "referral revocations file is not valid UTF-8".to_owned())?;
        let report = verify_referral_revocation(
            text,
            &RevocationOptions {
                now: expected.now,
                trusted_key_ids: expected.trusted_key_ids,
            },
            &HostVerifier {
                unavailable: expected.unavailable,
            },
        )
        .map_err(|refusal| format!("referral revocations refused: {}", refusal.code()))?;
        let not_after = parse_utc_seconds(&report.not_after)
            .ok_or_else(|| "referral revocations refused: invalid_timestamp".to_owned())?;
        Ok(Self {
            etag: format!("\"{}\"", hex(&Sha256::digest(&bytes))),
            bytes: Bytes::from(bytes),
            not_after,
        })
    }

    /// Remaining seconds through `not_after` (inclusive), or `None` once expired.
    pub fn remaining(&self, now: i64) -> Option<i64> {
        let remaining = self.not_after.saturating_sub(now);
        (remaining >= 0).then_some(remaining)
    }
}

/// Configuration rules for the discovery settings, with fixed diagnostics.
pub fn check_config(discovery: &DiscoveryConfig) -> Result<(), &'static str> {
    if discovery.room_keys.len() > MAX_ROOM_KEYS {
        return Err("at most 4 room keys may be configured");
    }
    let mut key_ids = BTreeSet::new();
    for key in &discovery.room_keys {
        if !signature::public_key_is_valid(key.alg, &key.public_key) {
            return Err("a room key does not decode for its algorithm");
        }
        if !key_ids.insert(key.key_id()) {
            return Err("a room key may be configured only once");
        }
    }
    if discovery.peers_path.is_some() && discovery.room_keys.is_empty() {
        return Err("a peer list needs at least one room key");
    }
    if discovery.room_key_rotations_path.is_some() && discovery.room_keys.is_empty() {
        return Err("room key rotations need at least one room key");
    }
    if discovery.referral_path.is_some() && discovery.room_keys.is_empty() {
        return Err("a served referral needs at least one room key");
    }
    if discovery.referral_revocations_path.is_some() && discovery.room_keys.is_empty() {
        return Err("served referral revocations need at least one room key");
    }
    Ok(())
}

#[cfg(test)]
pub(crate) mod tests;
