//! Signatures over a Merkle checkpoint head (`docs/MERKLE_CHECKPOINTS.md`, draft).
//!
//! This module holds the one Rust implementation of the length-prefixed
//! `agentciv-checkpoint-head/0.1` preimage. The loopback Rust host signs its own head with it,
//! a witness cosigns the same head with it, and `agentciv_reader::checkpoint` verifies both.
//! Keys are the existing seal key files and the algorithms are the existing ones; nothing new
//! is introduced.
//!
//! A verified signature shows only that the holder of the private key signed this exact world
//! id, tree size, root hash, role, and time. It does not show that the head is the only head
//! that key ever signed, that any event in the tree is true, or who the key holder is.

use crate::issue::{IssueError, MlDsaRandomness, SealKey};
use crate::seal::{
    SealAlgorithm, SealError, SealVerifier, compute_key_id, decode_base64_canonical, encode_base64,
};
use crate::timestamp::{format_utc_seconds, parse_utc_seconds};
use serde::{Deserialize, Serialize};
use std::fmt;

/// Version string of the signed HTTP Commons head document.
pub const HEAD_VERSION: &str = "agentciv-checkpoint-head/0.1-draft";
/// Domain separator for HTTP Commons checkpoint heads, ending in a NUL byte so no
/// line-based preimage in this repository can share a prefix with it.
pub const HEAD_PREIMAGE_DOMAIN: &[u8] = b"agentciv-checkpoint-head/0.1\0";
/// Version string of a signed MLS relay per-group checkpoint head document.
pub const MLS_HEAD_VERSION: &str = "agentciv-mls-checkpoint-head/0.1-draft";
/// Domain separator for MLS relay per-group checkpoint heads, strictly separate from HTTP Commons
/// heads so a signature made under one scope can never replay under the other even if a key were
/// reused.
pub const MLS_HEAD_PREIMAGE_DOMAIN: &[u8] = b"agentciv-mls-checkpoint-head/0.1\0";
/// Upper bound on a world or group id in a signed head.
pub const MAX_HEAD_WORLD_BYTES: usize = 1024;

/// Which protocol log a signed checkpoint head commits to.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HeadScope {
    /// HTTP Commons world log (`origin = agentciv/<world_id>`).
    #[default]
    HttpCommons,
    /// MLS relay per-group ciphertext log (`origin = agentciv-mls/<group_id>`).
    MlsRelay,
}

impl HeadScope {
    pub const fn version(self) -> &'static str {
        match self {
            Self::HttpCommons => HEAD_VERSION,
            Self::MlsRelay => MLS_HEAD_VERSION,
        }
    }

    pub const fn preimage_domain(self) -> &'static [u8] {
        match self {
            Self::HttpCommons => HEAD_PREIMAGE_DOMAIN,
            Self::MlsRelay => MLS_HEAD_PREIMAGE_DOMAIN,
        }
    }

    pub const fn origin_prefix(self) -> &'static str {
        match self {
            Self::HttpCommons => "agentciv",
            Self::MlsRelay => "agentciv-mls",
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::HttpCommons => "http_commons",
            Self::MlsRelay => "mls_relay",
        }
    }

    pub fn from_version(version: &str) -> Option<Self> {
        match version {
            HEAD_VERSION => Some(Self::HttpCommons),
            MLS_HEAD_VERSION => Some(Self::MlsRelay),
            _ => None,
        }
    }
}

/// Who signed. The role is part of the preimage, so a host signature is never a witness
/// cosignature and the reverse.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HeadRole {
    /// The host that operates the log.
    Host,
    /// A second party that checked consistency from the head it last saw.
    Witness,
}

impl HeadRole {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Host => "host",
            Self::Witness => "witness",
        }
    }

    /// The single role byte in the preimage.
    pub const fn byte(self) -> u8 {
        match self {
            Self::Host => 0x01,
            Self::Witness => 0x02,
        }
    }
}

/// The signed content every signature on one head shares.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HeadFields<'a> {
    pub world_id: &'a str,
    pub tree_size: u64,
    pub root_hash: &'a [u8; 32],
}

/// One signature on a head. `signed_at` is the signer's own claimed time.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HeadSignature {
    pub role: HeadRole,
    pub alg: SealAlgorithm,
    pub key_id: String,
    pub pubkey_b64: String,
    pub signed_at: String,
    pub signature_b64: String,
}

/// A head signing failure. Codes are stable snake_case strings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HeadSignError {
    /// The key's algorithm is not a head signing algorithm.
    UnsupportedAlgorithm,
    /// The world id is empty or longer than [`MAX_HEAD_WORLD_BYTES`].
    InvalidWorld,
    /// The time is outside 1970 to 9999.
    InvalidTime,
    Signing(IssueError),
}

impl HeadSignError {
    pub const fn code(self) -> &'static str {
        match self {
            Self::UnsupportedAlgorithm => "unsupported_algorithm",
            Self::InvalidWorld => "invalid_world",
            Self::InvalidTime => "invalid_timestamp",
            Self::Signing(error) => error.code(),
        }
    }
}

impl fmt::Display for HeadSignError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.code())
    }
}

impl std::error::Error for HeadSignError {}

/// Whether a head signature may use `alg`. SLH-DSA seal keys are not head keys: a head is
/// signed on every read and its 7,856-byte signature would dominate the response.
pub const fn head_algorithm_allowed(alg: SealAlgorithm) -> bool {
    matches!(
        alg,
        SealAlgorithm::Ed25519 | SealAlgorithm::MlDsa65 | SealAlgorithm::Ed25519MlDsa65
    )
}

/// Whether `world_id` (or MLS `group_id`) is safe to embed in a signed head and c2sp origin:
/// non-empty, bounded to [`MAX_HEAD_WORLD_BYTES`], and free of whitespace or control characters.
pub fn valid_world_id(world_id: &str) -> bool {
    !world_id.is_empty()
        && world_id.len() <= MAX_HEAD_WORLD_BYTES
        && !world_id
            .chars()
            .any(|character| character.is_control() || character.is_whitespace())
}

fn push_prefixed(output: &mut Vec<u8>, bytes: &[u8]) {
    output.extend_from_slice(&(bytes.len() as u64).to_be_bytes());
    output.extend_from_slice(bytes);
}

/// The exact bytes one signature covers for `scope`:
///
/// ```text
/// scope.preimage_domain()                   "agentciv-checkpoint-head/0.1\0" or "agentciv-mls-checkpoint-head/0.1\0"
/// || u8(role)                               0x01 host, 0x02 witness
/// || u64_be(len(world_id)) || utf8(world_id)
/// || u64_be(tree_size)
/// || root_hash                              32 bytes
/// || u64_be(len(signed_at)) || ascii(signed_at)
/// || u64_be(len(alg)) || ascii(alg)
/// || u64_be(len(key_id)) || ascii(key_id)
/// ```
pub fn build_scoped_head_preimage(
    scope: HeadScope,
    head: &HeadFields<'_>,
    role: HeadRole,
    signed_at: &str,
    alg: SealAlgorithm,
    key_id: &str,
) -> Vec<u8> {
    let domain = scope.preimage_domain();
    let mut preimage =
        Vec::with_capacity(domain.len() + 1 + 8 * 5 + head.world_id.len() + 32 + 20 + 17 + 64);
    preimage.extend_from_slice(domain);
    preimage.push(role.byte());
    push_prefixed(&mut preimage, head.world_id.as_bytes());
    preimage.extend_from_slice(&head.tree_size.to_be_bytes());
    preimage.extend_from_slice(head.root_hash);
    push_prefixed(&mut preimage, signed_at.as_bytes());
    push_prefixed(&mut preimage, alg.as_str().as_bytes());
    push_prefixed(&mut preimage, key_id.as_bytes());
    preimage
}

/// The exact bytes one HTTP Commons head signature covers.
pub fn build_head_preimage(
    head: &HeadFields<'_>,
    role: HeadRole,
    signed_at: &str,
    alg: SealAlgorithm,
    key_id: &str,
) -> Vec<u8> {
    build_scoped_head_preimage(HeadScope::HttpCommons, head, role, signed_at, alg, key_id)
}

/// Sign `head` for `scope` as `role` at `signed_at` (POSIX seconds) with a local seal key.
pub fn sign_scoped_head(
    scope: HeadScope,
    key: &SealKey,
    head: &HeadFields<'_>,
    role: HeadRole,
    signed_at: i64,
    randomness: MlDsaRandomness,
) -> Result<HeadSignature, HeadSignError> {
    if !head_algorithm_allowed(key.alg()) {
        return Err(HeadSignError::UnsupportedAlgorithm);
    }
    if !valid_world_id(head.world_id) {
        return Err(HeadSignError::InvalidWorld);
    }
    let signed_at = format_utc_seconds(signed_at).ok_or(HeadSignError::InvalidTime)?;
    let preimage =
        build_scoped_head_preimage(scope, head, role, &signed_at, key.alg(), key.key_id());
    let signature = key
        .sign(&preimage, randomness)
        .map_err(HeadSignError::Signing)?;
    Ok(HeadSignature {
        role,
        alg: key.alg(),
        key_id: key.key_id().to_owned(),
        pubkey_b64: encode_base64(key.pubkey()),
        signed_at,
        signature_b64: encode_base64(&signature),
    })
}

/// Sign an HTTP Commons `head` as `role` at `signed_at` (POSIX seconds) with a local seal key.
pub fn sign_head(
    key: &SealKey,
    head: &HeadFields<'_>,
    role: HeadRole,
    signed_at: i64,
    randomness: MlDsaRandomness,
) -> Result<HeadSignature, HeadSignError> {
    sign_scoped_head(
        HeadScope::HttpCommons,
        key,
        head,
        role,
        signed_at,
        randomness,
    )
}

/// Check one signature over `head` for `scope` and return its `signed_at` in POSIX seconds.
///
/// The public key is the one the signature carries; the caller decides whether its `key_id`
/// is one it pins. Without that pin a passing check means nothing.
pub fn verify_scoped_head_signature<V: SealVerifier + ?Sized>(
    scope: HeadScope,
    head: &HeadFields<'_>,
    signature: &HeadSignature,
    verifier: &V,
) -> Result<i64, SealError> {
    if !head_algorithm_allowed(signature.alg) {
        return Err(SealError::UnsupportedAlgorithm);
    }
    if !valid_world_id(head.world_id) {
        return Err(SealError::CryptographicVerificationFailed);
    }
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
    let signed_at =
        parse_utc_seconds(&signature.signed_at).ok_or(SealError::InvalidEvaluationTime)?;
    let preimage = build_scoped_head_preimage(
        scope,
        head,
        signature.role,
        &signature.signed_at,
        signature.alg,
        &signature.key_id,
    );
    verifier.verify(signature.alg, &pubkey, &preimage, &bytes)?;
    Ok(signed_at)
}

/// Check one HTTP Commons signature over `head` and return its `signed_at` in POSIX seconds.
pub fn verify_head_signature<V: SealVerifier + ?Sized>(
    head: &HeadFields<'_>,
    signature: &HeadSignature,
    verifier: &V,
) -> Result<i64, SealError> {
    verify_scoped_head_signature(HeadScope::HttpCommons, head, signature, verifier)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::seal_crypto::{DefaultSealVerifier, PQ_SEAL_ENABLED};
    use sha2::{Digest, Sha256};

    const CREATED: &str = "2026-12-01T00:00:00Z";
    const AT: i64 = 1_796_083_200;

    fn key(alg: SealAlgorithm, label: &str) -> SealKey {
        let seed: [u8; 32] = Sha256::digest(label.as_bytes()).into();
        let private = match alg {
            SealAlgorithm::Ed25519MlDsa65 => [seed, seed].concat(),
            _ => seed.to_vec(),
        };
        SealKey::from_private_key(alg, &private, CREATED).expect("test key")
    }

    fn fields<'a>(root: &'a [u8; 32]) -> HeadFields<'a> {
        HeadFields {
            world_id: "civ:head-test",
            tree_size: 3,
            root_hash: root,
        }
    }

    #[test]
    fn preimage_layout_is_exact() {
        let root = [0xabu8; 32];
        let key_id = "k".repeat(64);
        let preimage = build_head_preimage(
            &fields(&root),
            HeadRole::Witness,
            CREATED,
            SealAlgorithm::Ed25519,
            &key_id,
        );
        let mut expected = b"agentciv-checkpoint-head/0.1\0".to_vec();
        expected.push(0x02);
        expected.extend_from_slice(&13u64.to_be_bytes());
        expected.extend_from_slice(b"civ:head-test");
        expected.extend_from_slice(&3u64.to_be_bytes());
        expected.extend_from_slice(&root);
        expected.extend_from_slice(&20u64.to_be_bytes());
        expected.extend_from_slice(CREATED.as_bytes());
        expected.extend_from_slice(&7u64.to_be_bytes());
        expected.extend_from_slice(b"ed25519");
        expected.extend_from_slice(&64u64.to_be_bytes());
        expected.extend_from_slice(key_id.as_bytes());
        assert_eq!(preimage, expected);
        assert_eq!(HeadRole::Host.byte(), 0x01);
        assert_eq!(HeadRole::Host.as_str(), "host");
        assert_eq!(HeadRole::Witness.as_str(), "witness");
    }

    #[test]
    fn sign_and_verify_round_trip_and_every_field_is_bound() {
        let root = [7u8; 32];
        let other_root = [8u8; 32];
        let mut algorithms = vec![SealAlgorithm::Ed25519];
        if PQ_SEAL_ENABLED {
            algorithms.extend([SealAlgorithm::MlDsa65, SealAlgorithm::Ed25519MlDsa65]);
        }
        for alg in algorithms {
            let key = key(alg, "head-host");
            let head = fields(&root);
            let signature = sign_head(
                &key,
                &head,
                HeadRole::Host,
                AT,
                MlDsaRandomness::ZeroForTestVectors,
            )
            .expect("sign");
            assert_eq!(signature.signed_at, CREATED);
            assert_eq!(
                verify_head_signature(&head, &signature, &DefaultSealVerifier),
                Ok(AT)
            );

            let failed = Err(SealError::CryptographicVerificationFailed);
            for changed in [
                HeadFields {
                    world_id: "civ:head-tesu",
                    ..head
                },
                HeadFields {
                    tree_size: 4,
                    ..head
                },
                HeadFields {
                    root_hash: &other_root,
                    ..head
                },
            ] {
                assert_eq!(
                    verify_head_signature(&changed, &signature, &DefaultSealVerifier),
                    failed
                );
            }
            let mut as_witness = signature.clone();
            as_witness.role = HeadRole::Witness;
            assert_eq!(
                verify_head_signature(&head, &as_witness, &DefaultSealVerifier),
                failed
            );
            let mut later = signature.clone();
            later.signed_at = "2026-12-01T00:00:01Z".to_owned();
            assert_eq!(
                verify_head_signature(&head, &later, &DefaultSealVerifier),
                failed
            );
        }
    }

    #[test]
    fn malformed_signature_records_are_refused_before_verification() {
        let root = [7u8; 32];
        let head = fields(&root);
        let key = key(SealAlgorithm::Ed25519, "head-host");
        let good =
            sign_head(&key, &head, HeadRole::Host, AT, MlDsaRandomness::default()).expect("sign");
        let other = key_for_other();

        let mut case = good.clone();
        case.alg = SealAlgorithm::SlhDsaSha2_128s;
        assert_eq!(
            verify_head_signature(&head, &case, &DefaultSealVerifier),
            Err(SealError::UnsupportedAlgorithm)
        );

        let mut case = good.clone();
        case.pubkey_b64 = "not base64".to_owned();
        assert_eq!(
            verify_head_signature(&head, &case, &DefaultSealVerifier),
            Err(SealError::InvalidBase64)
        );

        let mut case = good.clone();
        case.pubkey_b64 = encode_base64(&[1u8; 31]);
        assert_eq!(
            verify_head_signature(&head, &case, &DefaultSealVerifier),
            Err(SealError::InvalidPubkeyLength)
        );

        let mut case = good.clone();
        case.signature_b64 = encode_base64(&[1u8; 63]);
        assert_eq!(
            verify_head_signature(&head, &case, &DefaultSealVerifier),
            Err(SealError::InvalidSignatureLength)
        );

        let mut case = good.clone();
        case.pubkey_b64 = encode_base64(other.pubkey());
        assert_eq!(
            verify_head_signature(&head, &case, &DefaultSealVerifier),
            Err(SealError::KeyIdMismatch)
        );

        let mut case = good.clone();
        case.signed_at = "2026-12-01 00:00:00".to_owned();
        assert_eq!(
            verify_head_signature(&head, &case, &DefaultSealVerifier),
            Err(SealError::InvalidEvaluationTime)
        );

        let empty_world = HeadFields {
            world_id: "",
            ..head
        };
        assert_eq!(
            verify_head_signature(&empty_world, &good, &DefaultSealVerifier),
            Err(SealError::CryptographicVerificationFailed)
        );
    }

    fn key_for_other() -> SealKey {
        key(SealAlgorithm::Ed25519, "head-other")
    }

    #[test]
    fn signing_refuses_bad_inputs_with_stable_codes() {
        let root = [7u8; 32];
        let head = fields(&root);
        let key = key(SealAlgorithm::Ed25519, "head-host");
        let long_world = "w".repeat(MAX_HEAD_WORLD_BYTES + 1);
        for world_id in [
            "",
            long_world.as_str(),
            "civ:bad world",
            "civ:bad\nworld",
            "civ:bad\u{00a0}world",
            "civ:bad\x00world",
        ] {
            let error = sign_head(
                &key,
                &HeadFields { world_id, ..head },
                HeadRole::Host,
                AT,
                MlDsaRandomness::default(),
            )
            .expect_err("world");
            assert_eq!(error, HeadSignError::InvalidWorld);
            assert_eq!(error.to_string(), "invalid_world");
        }
        let mls_sig = sign_scoped_head(
            HeadScope::MlsRelay,
            &key,
            &head,
            HeadRole::Host,
            AT,
            MlDsaRandomness::ZeroForTestVectors,
        )
        .expect("mls sign");
        assert_eq!(
            verify_scoped_head_signature(
                HeadScope::MlsRelay,
                &head,
                &mls_sig,
                &DefaultSealVerifier
            ),
            Ok(AT)
        );
        // Cross-scope replay under the exact same key and id MUST fail.
        assert_eq!(
            verify_head_signature(&head, &mls_sig, &DefaultSealVerifier),
            Err(SealError::CryptographicVerificationFailed)
        );
        assert_eq!(HeadScope::HttpCommons.as_str(), "http_commons");
        assert_eq!(HeadScope::MlsRelay.as_str(), "mls_relay");
        assert_eq!(HeadScope::HttpCommons.origin_prefix(), "agentciv");
        assert_eq!(HeadScope::MlsRelay.origin_prefix(), "agentciv-mls");
        assert_eq!(
            HeadScope::from_version(HEAD_VERSION),
            Some(HeadScope::HttpCommons)
        );
        assert_eq!(
            HeadScope::from_version(MLS_HEAD_VERSION),
            Some(HeadScope::MlsRelay)
        );
        assert_eq!(HeadScope::from_version("other"), None);
        let error = sign_head(&key, &head, HeadRole::Host, -1, MlDsaRandomness::default())
            .expect_err("time");
        assert_eq!(error.code(), "invalid_timestamp");
        assert_eq!(
            HeadSignError::UnsupportedAlgorithm.code(),
            "unsupported_algorithm"
        );
        assert_eq!(
            HeadSignError::Signing(IssueError::RandomnessUnavailable).code(),
            IssueError::RandomnessUnavailable.code()
        );
        assert!(!head_algorithm_allowed(SealAlgorithm::SlhDsaSha2_128s));
    }

    #[cfg(feature = "pq-seal")]
    #[test]
    fn slh_dsa_keys_do_not_sign_heads() {
        let root = [7u8; 32];
        let key = SealKey::generate(SealAlgorithm::SlhDsaSha2_128s, CREATED).expect("slh key");
        assert_eq!(
            sign_head(
                &key,
                &fields(&root),
                HeadRole::Host,
                AT,
                MlDsaRandomness::default()
            ),
            Err(HeadSignError::UnsupportedAlgorithm)
        );
    }
}
