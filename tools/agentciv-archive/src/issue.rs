//! Offline issuing of detached archive root seals and renewal seals from a local key file.
//!
//! This module generates keys, reads and writes the versioned key file
//! (`agentciv-archive-seal-key/0.1-draft`, `schemas/archive-seal-key.schema.json`), and signs
//! the existing `agentciv-archive-seal-v1` and `agentciv-archive-renewal-v1` preimages. Every
//! issued file is checked with the same verifier that `verify-seal` and `verify-seal-chain` use
//! before it is returned.
//!
//! Issuing shows only that whoever held the key file signed the exact preimage bytes. Key
//! custody is the operator's. A seal does not establish identity, authority, truth, copying
//! permission, or time: `sealed_at` is the signer's claim. A seal that was handed to someone
//! cannot be recalled by deleting the key or the local file.
//!
//! ML-DSA-65 signatures use the hedged (randomized) FIPS 204 `ML-DSA.Sign`, the standard's
//! recommended default, through the `ml-dsa` crate's own `sign_randomized` with the operating
//! system random number generator (`getrandom::SysRng`). Issued ML-DSA-65 and hybrid signatures
//! are therefore not byte-reproducible; verification is unaffected. Ed25519 is deterministic by
//! definition. SLH-DSA-SHA2-128s signatures use the hedged FIPS 205 `slh_sign` (Algorithm 22)
//! through the `fips205` crate's `try_sign_with_rng`, with a fresh 16-byte `opt_rand` from the
//! same operating system source, so they are not byte-reproducible either.
//! [`MlDsaRandomness::ZeroForTestVectors`] selects the deterministic variants (ML-DSA
//! `sign_deterministic`, SLH-DSA `opt_rand = PK.seed`) and exists only so the recorded test
//! vectors can be regenerated; the command line never uses it.

use crate::json;
use crate::renewal::{
    ArchiveSealRenewal, RENEWAL_PREIMAGE_VERSION, RENEWAL_VERSION, build_renewal_preimage,
    check_renewal, parse_renewal_document, seal_file_sha256,
};
use crate::seal::{
    ArchiveSeal, MAX_SEAL_BYTES, MAX_SIGNER_NOTE_BYTES, PREIMAGE_VERSION, RootDigestSummary,
    SEAL_VERSION, SealAlgorithm, SealError, SealVerifier, TimeAnchor, build_seal_preimage,
    check_seal_against, compute_key_id, compute_root_digest, compute_seal_preimage_sha256,
    decode_base64_canonical, encode_base64, validate_time_anchor, verify_seal_envelope,
};
use crate::seal_crypto::{DefaultSealVerifier, PQ_SEAL_ENABLED};
use crate::timestamp::{format_utc_seconds, parse_utc_seconds};
use serde::{Deserialize, Serialize};
use std::fmt::{self, Write as _};
use zeroize::Zeroizing;

/// Version tag of the local seal key file.
pub const KEY_FILE_VERSION: &str = "agentciv-archive-seal-key/0.1-draft";
/// Upper bound on a key file read from disk.
pub const MAX_KEY_FILE_BYTES: usize = 16 * 1024;
/// Upper bound on a caller-supplied time anchor JSON file.
pub const MAX_TIME_ANCHOR_FILE_BYTES: usize = 32 * 1024;
/// The algorithm `keygen` uses when none is named: the RFC 10073 hybrid.
pub const RECOMMENDED_ALGORITHM: SealAlgorithm = SealAlgorithm::Ed25519MlDsa65;
/// `sealed_at` in an issued file is the signer's own claim, never time evidence.
pub const SEALED_AT_BASIS: &str = "signer_claimed";

/// An issuing failure. Codes are stable snake_case strings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IssueError {
    /// The algorithm cannot be issued by this build (`ml-dsa-65`, `ed25519+ml-dsa-65`, and
    /// `slh-dsa-sha2-128s` need `pq-seal`).
    UnsupportedAlgorithm,
    UnknownAlgorithm,
    KeyFileTooLarge,
    /// Not a key file: JSON, member names, version, `created_at`, or `key_id` shape.
    InvalidKeyFile,
    InvalidBase64,
    InvalidPrivateKeyLength,
    /// The recorded public key or `key_id` is not the one the private key derives.
    KeyMaterialMismatch,
    InvalidSealedAt,
    InvalidCreatedAt,
    SignerNoteTooLarge,
    TimeAnchorFileTooLarge,
    InvalidTimeAnchor,
    RandomnessUnavailable,
    /// The freshly signed file did not pass the verifier. Nothing is written.
    SelfVerificationFailed,
    /// The bundle, or a time anchor's binding, failed with this seal code.
    Seal(SealError),
    /// The prior link given to `renew` failed with this seal code.
    Prior(SealError),
}

impl IssueError {
    pub const fn code(self) -> &'static str {
        match self {
            Self::UnsupportedAlgorithm => "unsupported_algorithm",
            Self::UnknownAlgorithm => "unknown_algorithm",
            Self::KeyFileTooLarge => "key_file_too_large",
            Self::InvalidKeyFile => "invalid_key_file",
            Self::InvalidBase64 => "invalid_base64",
            Self::InvalidPrivateKeyLength => "invalid_private_key_length",
            Self::KeyMaterialMismatch => "key_material_mismatch",
            Self::InvalidSealedAt => "invalid_sealed_at",
            Self::InvalidCreatedAt => "invalid_created_at",
            Self::SignerNoteTooLarge => "signer_note_too_large",
            Self::TimeAnchorFileTooLarge => "time_anchor_file_too_large",
            Self::InvalidTimeAnchor => "invalid_time_anchor",
            Self::RandomnessUnavailable => "randomness_unavailable",
            Self::SelfVerificationFailed => "self_verification_failed",
            Self::Seal(error) | Self::Prior(error) => error.code(),
        }
    }
}

impl fmt::Display for IssueError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Prior(error) => write!(formatter, "prior link: {}", error.code()),
            other => formatter.write_str(other.code()),
        }
    }
}

impl std::error::Error for IssueError {}

/// Parse an algorithm name.
pub fn parse_algorithm(name: &str) -> Result<SealAlgorithm, IssueError> {
    SealAlgorithm::ALL
        .into_iter()
        .find(|alg| alg.as_str() == name)
        .ok_or(IssueError::UnknownAlgorithm)
}

/// Whether this build can generate keys for and sign with `alg`.
pub const fn issuing_supported(alg: SealAlgorithm) -> bool {
    match alg {
        SealAlgorithm::Ed25519 => true,
        SealAlgorithm::MlDsa65 | SealAlgorithm::Ed25519MlDsa65 | SealAlgorithm::SlhDsaSha2_128s => {
            PQ_SEAL_ENABLED
        }
    }
}

/// Private key bytes stored in the key file for `alg`: the 32-byte Ed25519 secret key, the
/// 32-byte FIPS 204 ML-DSA-65 seed `xi`, the 64-byte RFC 10073 composite private key
/// `ml_dsa_65_seed || ed25519_secret`, or the 64-byte FIPS 205 SLH-DSA-SHA2-128s private key
/// `SK.seed || SK.prf || PK.seed || PK.root` (16 bytes each).
pub const fn private_key_len(alg: SealAlgorithm) -> Option<usize> {
    match alg {
        SealAlgorithm::Ed25519 | SealAlgorithm::MlDsa65 => Some(32),
        SealAlgorithm::Ed25519MlDsa65 | SealAlgorithm::SlhDsaSha2_128s => Some(64),
    }
}

/// Random bytes a new key needs: the private key itself, except for SLH-DSA-SHA2-128s, whose
/// key generation (FIPS 205 Algorithm 21) draws only `SK.seed`, `SK.prf`, and `PK.seed` and
/// computes `PK.root`.
const fn key_seed_len(alg: SealAlgorithm) -> Option<usize> {
    match alg {
        SealAlgorithm::SlhDsaSha2_128s => Some(48),
        other => private_key_len(other),
    }
}

/// Accept only the canonical `YYYY-MM-DDTHH:MM:SSZ` form the seal schema allows.
pub fn canonical_utc(text: &str) -> Option<i64> {
    let seconds = parse_utc_seconds(text)?;
    (format_utc_seconds(seconds)? == text).then_some(seconds)
}

fn ed25519_signing_key(secret: &[u8]) -> Result<ed25519_dalek::SigningKey, IssueError> {
    let secret: &[u8; 32] = secret
        .try_into()
        .map_err(|_| IssueError::InvalidPrivateKeyLength)?;
    Ok(ed25519_dalek::SigningKey::from_bytes(secret))
}

#[cfg(feature = "pq-seal")]
mod mldsa {
    use super::{IssueError, MlDsaRandomness};
    use ml_dsa::{ExpandedSigningKey, MlDsa65, Seed, Signature, SigningKey};
    use zeroize::Zeroizing;

    pub fn signing_key(seed: &[u8]) -> Result<SigningKey<MlDsa65>, IssueError> {
        let seed =
            Zeroizing::new(Seed::try_from(seed).map_err(|_| IssueError::InvalidPrivateKeyLength)?);
        Ok(SigningKey::<MlDsa65>::from_seed(&seed))
    }

    pub fn public(key: &SigningKey<MlDsa65>) -> Vec<u8> {
        key.expanded_key().verifying_key().encode().to_vec()
    }

    /// FIPS 204 Algorithm 2 `ML-DSA.Sign` with application context `ctx`, through the crate's
    /// supported entry points: `sign_randomized` with the operating system random number
    /// generator for hedged signing, `sign_deterministic` only for test vectors.
    pub fn sign(
        key: &SigningKey<MlDsa65>,
        message: &[u8],
        ctx: &[u8],
        randomness: MlDsaRandomness,
    ) -> Result<Vec<u8>, IssueError> {
        let expanded = key.expanded_key();
        let signature = match randomness {
            MlDsaRandomness::Hedged => sign_hedged(expanded, message, ctx)?,
            MlDsaRandomness::ZeroForTestVectors => expanded
                .sign_deterministic(message, ctx)
                .map_err(|_| IssueError::SelfVerificationFailed)?,
        };
        Ok(signature.encode().to_vec())
    }

    /// The crate's opaque error covers a random number generator failure (and a context over
    /// 255 bytes, which the fixed contexts here never reach).
    #[cfg(not(target_arch = "wasm32"))]
    fn sign_hedged(
        key: &ExpandedSigningKey<MlDsa65>,
        message: &[u8],
        ctx: &[u8],
    ) -> Result<Signature<MlDsa65>, IssueError> {
        key.sign_randomized(message, ctx, &mut getrandom::SysRng)
            .map_err(|_| IssueError::RandomnessUnavailable)
    }

    #[cfg(target_arch = "wasm32")]
    fn sign_hedged(
        _key: &ExpandedSigningKey<MlDsa65>,
        _message: &[u8],
        _ctx: &[u8],
    ) -> Result<Signature<MlDsa65>, IssueError> {
        Err(IssueError::RandomnessUnavailable)
    }
}

#[cfg(feature = "pq-seal")]
mod slh {
    //! FIPS 205 SLH-DSA-SHA2-128s through the `fips205` crate.

    use super::{IssueError, MlDsaRandomness};
    use fips205::slh_dsa_sha2_128s::{KG, N, PrivateKey, SK_LEN};
    use fips205::traits::{KeyGen, SerDes, Signer};
    use fips205::{CryptoRng, RngCore, RngError};
    use zeroize::Zeroizing;

    /// Decode `SK.seed || SK.prf || PK.seed || PK.root`. The crate recomputes `PK.root` from
    /// the three seeds and refuses a mismatch, which is reported as `key_material_mismatch`.
    pub fn private_key(private: &[u8]) -> Result<PrivateKey, IssueError> {
        let bytes: Zeroizing<[u8; SK_LEN]> = Zeroizing::new(
            private
                .try_into()
                .map_err(|_| IssueError::InvalidPrivateKeyLength)?,
        );
        PrivateKey::try_from_bytes(*bytes).map_err(|_| IssueError::KeyMaterialMismatch)
    }

    pub fn public(key: &PrivateKey) -> Vec<u8> {
        key.get_public_key().into_bytes().to_vec()
    }

    /// FIPS 205 Algorithm 21 from `SK.seed || SK.prf || PK.seed` (48 random bytes), returning
    /// the 64-byte private key encoding.
    pub fn private_from_seeds(seeds: &[u8]) -> Result<Zeroizing<Vec<u8>>, IssueError> {
        let seeds: &[u8; 3 * N] = seeds
            .try_into()
            .map_err(|_| IssueError::InvalidPrivateKeyLength)?;
        let mut parts = Zeroizing::new([[0u8; N]; 3]);
        for (part, chunk) in parts.iter_mut().zip(seeds.as_chunks::<N>().0) {
            *part = *chunk;
        }
        let (_, key) = KG::keygen_from_seed(&parts[0], &parts[1], &parts[2]);
        Ok(Zeroizing::new(Zeroizing::new(key.into_bytes()).to_vec()))
    }

    /// Supplies FIPS 205 `opt_rand` from the operating system random number generator. The
    /// crate draws randomness only through `try_fill_bytes`.
    struct OsRandom;

    const RNG_FAILURE: core::num::NonZeroU32 =
        match core::num::NonZeroU32::new(RngError::CUSTOM_START) {
            Some(code) => code,
            None => core::num::NonZeroU32::MAX,
        };

    impl RngCore for OsRandom {
        fn next_u32(&mut self) -> u32 {
            let mut bytes = [0u8; 4];
            self.fill_bytes(&mut bytes);
            u32::from_le_bytes(bytes)
        }

        fn next_u64(&mut self) -> u64 {
            let mut bytes = [0u8; 8];
            self.fill_bytes(&mut bytes);
            u64::from_le_bytes(bytes)
        }

        fn fill_bytes(&mut self, dest: &mut [u8]) {
            assert!(
                self.try_fill_bytes(dest).is_ok(),
                "operating system random number generator failed"
            );
        }

        fn try_fill_bytes(&mut self, dest: &mut [u8]) -> Result<(), RngError> {
            fill(dest).map_err(|_| RngError::from(RNG_FAILURE))
        }
    }

    impl CryptoRng for OsRandom {}

    #[cfg(not(target_arch = "wasm32"))]
    fn fill(dest: &mut [u8]) -> Result<(), IssueError> {
        super::fill_random(dest)
    }

    #[cfg(target_arch = "wasm32")]
    fn fill(_dest: &mut [u8]) -> Result<(), IssueError> {
        Err(IssueError::RandomnessUnavailable)
    }

    /// FIPS 205 Algorithm 22 `slh_sign` (pure) with application context `ctx`: hedged with a
    /// fresh `opt_rand`, or deterministic (`opt_rand = PK.seed`) only for test vectors. The
    /// crate's opaque error covers a random number generator failure (and a context over 255
    /// bytes, which the fixed contexts here never reach).
    pub fn sign(
        key: &PrivateKey,
        message: &[u8],
        ctx: &[u8],
        randomness: MlDsaRandomness,
    ) -> Result<Vec<u8>, IssueError> {
        let hedged = randomness == MlDsaRandomness::Hedged;
        key.try_sign_with_rng(&mut OsRandom, message, ctx, hedged)
            .map(|signature| signature.to_vec())
            .map_err(|_| IssueError::RandomnessUnavailable)
    }
}

fn derive_public(alg: SealAlgorithm, private: &[u8]) -> Result<Vec<u8>, IssueError> {
    match alg {
        SealAlgorithm::Ed25519 => Ok(ed25519_signing_key(private)?
            .verifying_key()
            .to_bytes()
            .to_vec()),
        #[cfg(feature = "pq-seal")]
        SealAlgorithm::MlDsa65 => Ok(mldsa::public(&mldsa::signing_key(private)?)),
        #[cfg(feature = "pq-seal")]
        SealAlgorithm::Ed25519MlDsa65 => {
            let (ml_seed, ed_secret) = private.split_at(32);
            let mut public = mldsa::public(&mldsa::signing_key(ml_seed)?);
            public.extend_from_slice(&ed25519_signing_key(ed_secret)?.verifying_key().to_bytes());
            Ok(public)
        }
        #[cfg(feature = "pq-seal")]
        SealAlgorithm::SlhDsaSha2_128s => Ok(slh::public(&slh::private_key(private)?)),
        #[cfg(not(feature = "pq-seal"))]
        _ => Err(IssueError::UnsupportedAlgorithm),
    }
}

/// A local seal signing key. The private bytes are zeroized on drop and never printed by
/// `Debug`.
pub struct SealKey {
    alg: SealAlgorithm,
    private: Zeroizing<Vec<u8>>,
    pubkey: Vec<u8>,
    key_id: String,
    created_at: String,
}

impl fmt::Debug for SealKey {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("SealKey")
            .field("alg", &self.alg)
            .field("key_id", &self.key_id)
            .field("created_at", &self.created_at)
            .finish_non_exhaustive()
    }
}

/// The public part of a key file: everything `keygen` prints.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PublicKeySummary {
    pub key_file_version: String,
    pub alg: SealAlgorithm,
    pub key_id: String,
    pub pubkey_b64: String,
    pub created_at: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct KeyFileDocument {
    key_file_version: String,
    alg: SealAlgorithm,
    key_id: String,
    created_at: String,
    pubkey_b64: String,
    private_key_b64: String,
}

impl SealKey {
    /// Build a key from raw private key bytes (see [`private_key_len`]).
    pub fn from_private_key(
        alg: SealAlgorithm,
        private: &[u8],
        created_at: &str,
    ) -> Result<Self, IssueError> {
        if !issuing_supported(alg) {
            return Err(IssueError::UnsupportedAlgorithm);
        }
        if canonical_utc(created_at).is_none() {
            return Err(IssueError::InvalidCreatedAt);
        }
        if Some(private.len()) != private_key_len(alg) {
            return Err(IssueError::InvalidPrivateKeyLength);
        }
        let pubkey = derive_public(alg, private)?;
        Ok(Self {
            alg,
            private: Zeroizing::new(private.to_vec()),
            key_id: compute_key_id(alg, &pubkey),
            pubkey,
            created_at: created_at.to_owned(),
        })
    }

    /// Generate a new key from the operating system CSPRNG.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn generate(alg: SealAlgorithm, created_at: &str) -> Result<Self, IssueError> {
        Self::generate_with(alg, created_at, fill_random)
    }

    /// Generate a key with a caller-supplied randomness source (used by tests to exercise
    /// a failing source).
    pub fn generate_with(
        alg: SealAlgorithm,
        created_at: &str,
        fill: impl FnOnce(&mut [u8]) -> Result<(), IssueError>,
    ) -> Result<Self, IssueError> {
        if !issuing_supported(alg) {
            return Err(IssueError::UnsupportedAlgorithm);
        }
        let length = key_seed_len(alg).ok_or(IssueError::UnsupportedAlgorithm)?;
        let mut seed = Zeroizing::new(vec![0u8; length]);
        fill(&mut seed)?;
        #[cfg(feature = "pq-seal")]
        if alg == SealAlgorithm::SlhDsaSha2_128s {
            return Self::from_private_key(alg, &slh::private_from_seeds(&seed)?, created_at);
        }
        Self::from_private_key(alg, &seed, created_at)
    }

    /// Parse and check a key file. The recorded public key and `key_id` must equal the ones
    /// derived from the private key.
    pub fn parse_key_file(text: &str) -> Result<Self, IssueError> {
        if text.len() > MAX_KEY_FILE_BYTES {
            return Err(IssueError::KeyFileTooLarge);
        }
        let document: KeyFileDocument =
            serde_json::from_str(text).map_err(|_| IssueError::InvalidKeyFile)?;
        let private_b64 = Zeroizing::new(document.private_key_b64);
        if document.key_file_version != KEY_FILE_VERSION {
            return Err(IssueError::InvalidKeyFile);
        }
        if !issuing_supported(document.alg) {
            return Err(IssueError::UnsupportedAlgorithm);
        }
        if document.key_id.len() != 64
            || !document
                .key_id
                .bytes()
                .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
        {
            return Err(IssueError::InvalidKeyFile);
        }
        let private = Zeroizing::new(
            decode_base64_canonical(&private_b64).map_err(|_| IssueError::InvalidBase64)?,
        );
        let key = Self::from_private_key(document.alg, &private, &document.created_at)?;
        if document.pubkey_b64 != encode_base64(&key.pubkey) || document.key_id != key.key_id {
            return Err(IssueError::KeyMaterialMismatch);
        }
        Ok(key)
    }

    /// Serialize the key file, private key included. The result is zeroized on drop.
    pub fn to_key_file(&self) -> Zeroizing<String> {
        let private_b64 = Zeroizing::new(encode_base64(&self.private));
        let pubkey_b64 = encode_base64(&self.pubkey);
        let mut text = Zeroizing::new(String::with_capacity(
            256 + pubkey_b64.len() + private_b64.len(),
        ));
        // Every value is ASCII from a fixed alphabet, so no JSON escaping is needed.
        let _ = write!(
            text,
            "{{\n  \"key_file_version\": \"{KEY_FILE_VERSION}\",\n  \"alg\": \"{}\",\n  \"key_id\": \"{}\",\n  \"created_at\": \"{}\",\n  \"pubkey_b64\": \"{pubkey_b64}\",\n  \"private_key_b64\": \"{}\"\n}}\n",
            self.alg.as_str(),
            self.key_id,
            self.created_at,
            private_b64.as_str(),
        );
        text
    }

    pub fn alg(&self) -> SealAlgorithm {
        self.alg
    }

    pub fn key_id(&self) -> &str {
        &self.key_id
    }

    pub fn pubkey(&self) -> &[u8] {
        &self.pubkey
    }

    pub fn created_at(&self) -> &str {
        &self.created_at
    }

    pub fn public_summary(&self) -> PublicKeySummary {
        PublicKeySummary {
            key_file_version: KEY_FILE_VERSION.to_owned(),
            alg: self.alg,
            key_id: self.key_id.clone(),
            pubkey_b64: encode_base64(&self.pubkey),
            created_at: self.created_at.clone(),
        }
    }

    /// Sign `message` (an exact preimage) under this key's algorithm with an empty
    /// application context, as `DefaultSealVerifier` verifies.
    pub fn sign(&self, message: &[u8], randomness: MlDsaRandomness) -> Result<Vec<u8>, IssueError> {
        use ed25519_dalek::Signer as _;
        // Only ML-DSA-65 and SLH-DSA use `randomness`; builds without `pq-seal` sign Ed25519
        // alone.
        #[cfg(not(feature = "pq-seal"))]
        let _ = randomness;
        match self.alg {
            SealAlgorithm::Ed25519 => Ok(ed25519_signing_key(&self.private)?
                .sign(message)
                .to_bytes()
                .to_vec()),
            #[cfg(feature = "pq-seal")]
            SealAlgorithm::MlDsa65 => mldsa::sign(
                &mldsa::signing_key(&self.private)?,
                message,
                b"",
                randomness,
            ),
            #[cfg(feature = "pq-seal")]
            SealAlgorithm::Ed25519MlDsa65 => {
                use crate::seal_crypto::{
                    COMPOSITE_LABEL_MLDSA65_ED25519_SHA512, composite_message_representative,
                };
                let representative = composite_message_representative(message, b"")
                    .map_err(|_| IssueError::SelfVerificationFailed)?;
                let (ml_seed, ed_secret) = self.private.split_at(32);
                let mut signature = mldsa::sign(
                    &mldsa::signing_key(ml_seed)?,
                    &representative,
                    COMPOSITE_LABEL_MLDSA65_ED25519_SHA512,
                    randomness,
                )?;
                signature.extend_from_slice(
                    &ed25519_signing_key(ed_secret)?
                        .sign(&representative)
                        .to_bytes(),
                );
                Ok(signature)
            }
            #[cfg(feature = "pq-seal")]
            SealAlgorithm::SlhDsaSha2_128s => {
                slh::sign(&slh::private_key(&self.private)?, message, b"", randomness)
            }
            #[cfg(not(feature = "pq-seal"))]
            _ => Err(IssueError::UnsupportedAlgorithm),
        }
    }
}

/// Which signing variant the randomized post-quantum algorithms use: FIPS 204 Algorithm 2 for
/// ML-DSA-65 (alone and inside the hybrid) and FIPS 205 Algorithm 22 for SLH-DSA-SHA2-128s.
/// Ed25519 is deterministic by definition and ignores it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MlDsaRandomness {
    /// Hedged signing with fresh operating system randomness (`ml-dsa` `sign_randomized`;
    /// `fips205` `try_sign_with_rng` with a fresh 16-byte `opt_rand`): the default and the only
    /// mode the command line uses.
    #[default]
    Hedged,
    /// Deterministic signing (`ml-dsa` `sign_deterministic` with `rnd` = 32 zero bytes;
    /// SLH-DSA with `opt_rand = PK.seed`). Only for regenerating recorded test vectors byte for
    /// byte; do not use it to issue real seals.
    ZeroForTestVectors,
}

#[cfg(not(target_arch = "wasm32"))]
fn fill_random(buffer: &mut [u8]) -> Result<(), IssueError> {
    getrandom::fill(buffer).map_err(|_| IssueError::RandomnessUnavailable)
}

/// Optional inputs shared by `issue_seal` and `issue_renewal`.
#[derive(Clone, Copy, Debug, Default)]
pub struct IssueOptions<'a> {
    /// The signer's claimed time, `YYYY-MM-DDTHH:MM:SSZ`. Required.
    pub sealed_at: &'a str,
    /// Untrusted display text, at most 256 UTF-8 bytes. Not signed.
    pub signer_note: Option<&'a str>,
    /// A time anchor object (JSON) the caller already holds. Its `anchored_digest_sha256`
    /// must equal the SHA-256 of this exact preimage. Nothing is fetched.
    pub time_anchor_json: Option<&'a str>,
    /// ML-DSA-65 `rnd` source. Leave as the default (`Hedged`) for real seals.
    pub ml_dsa_randomness: MlDsaRandomness,
}

/// What was issued. `file` holds the exact bytes to write.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IssuedFile {
    pub file: String,
    pub report: IssueReport,
}

/// The report printed after issuing.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct IssueReport {
    /// `seal` or `renewal`.
    pub kind: String,
    pub alg: SealAlgorithm,
    pub key_id: String,
    pub bundle_sha256: String,
    pub root_digest_sha256: String,
    pub record_count: usize,
    pub prior_seal_sha256: Option<String>,
    /// SHA-256 of the signed preimage: the digest a time anchor must bind.
    pub preimage_sha256: String,
    /// SHA-256 of the exact issued file bytes: the digest a later renewal commits to.
    pub file_sha256: String,
    pub sealed_at: String,
    pub sealed_at_basis: String,
    pub time_anchor_present: bool,
    /// Always `not_attempted`: issuing binds a supplied anchor but does not check it
    /// against trust roots. Use `verify-seal` or `verify-seal-chain` with a policy.
    pub time_anchor_verification: String,
    pub self_verified: bool,
    pub pq_seal_feature_enabled: bool,
    pub source_authenticity: String,
    pub authority_transferred: bool,
}

fn check_options(options: &IssueOptions<'_>) -> Result<(), IssueError> {
    if canonical_utc(options.sealed_at).is_none() {
        return Err(IssueError::InvalidSealedAt);
    }
    if options
        .signer_note
        .is_some_and(|note| note.len() > MAX_SIGNER_NOTE_BYTES)
    {
        return Err(IssueError::SignerNoteTooLarge);
    }
    Ok(())
}

fn bind_time_anchor(
    options: &IssueOptions<'_>,
    preimage_sha256: &str,
) -> Result<Option<TimeAnchor>, IssueError> {
    let Some(text) = options.time_anchor_json else {
        return Ok(None);
    };
    if text.len() > MAX_TIME_ANCHOR_FILE_BYTES {
        return Err(IssueError::TimeAnchorFileTooLarge);
    }
    let value = json::parse(text).map_err(|_| IssueError::InvalidTimeAnchor)?;
    let anchor: TimeAnchor =
        serde_json::from_value(value).map_err(|_| IssueError::InvalidTimeAnchor)?;
    if canonical_utc(&anchor.observed_at).is_none() {
        return Err(IssueError::InvalidTimeAnchor);
    }
    validate_time_anchor(&anchor, preimage_sha256).map_err(IssueError::Seal)?;
    Ok(Some(anchor))
}

fn serialize<T: Serialize>(document: &T) -> Result<String, IssueError> {
    let mut text =
        serde_json::to_string_pretty(document).map_err(|_| IssueError::SelfVerificationFailed)?;
    text.push('\n');
    Ok(text)
}

fn report(
    kind: &str,
    key: &SealKey,
    summary: &RootDigestSummary,
    prior_seal_sha256: Option<String>,
    preimage_sha256: String,
    file: &str,
    options: &IssueOptions<'_>,
) -> IssueReport {
    IssueReport {
        kind: kind.to_owned(),
        alg: key.alg,
        key_id: key.key_id.clone(),
        bundle_sha256: summary.bundle_sha256.clone(),
        root_digest_sha256: summary.root_digest_sha256.clone(),
        record_count: summary.record_count,
        prior_seal_sha256,
        preimage_sha256,
        file_sha256: seal_file_sha256(file),
        sealed_at: options.sealed_at.to_owned(),
        sealed_at_basis: SEALED_AT_BASIS.to_owned(),
        time_anchor_present: options.time_anchor_json.is_some(),
        time_anchor_verification: if options.time_anchor_json.is_some() {
            "not_attempted"
        } else {
            "not_present"
        }
        .to_owned(),
        self_verified: true,
        pq_seal_feature_enabled: PQ_SEAL_ENABLED,
        source_authenticity: "key_possession_only".to_owned(),
        authority_transferred: false,
    }
}

/// Sign a detached root seal over `bundle_input`, then verify the result with
/// `DefaultSealVerifier` before returning it.
pub fn issue_seal(
    bundle_input: &str,
    key: &SealKey,
    options: &IssueOptions<'_>,
) -> Result<IssuedFile, IssueError> {
    check_options(options)?;
    let summary = compute_root_digest(bundle_input).map_err(IssueError::Seal)?;
    let preimage = build_seal_preimage(
        &summary.bundle_sha256,
        &summary.root_digest_sha256,
        key.alg,
        &key.key_id,
        options.sealed_at,
    );
    let preimage_sha256 = compute_seal_preimage_sha256(&preimage);
    let time_anchor = bind_time_anchor(options, &preimage_sha256)?;
    let signature = key.sign(preimage.as_bytes(), options.ml_dsa_randomness)?;
    let seal = ArchiveSeal {
        seal_version: SEAL_VERSION.to_owned(),
        bundle_sha256: summary.bundle_sha256.clone(),
        root_digest_sha256: summary.root_digest_sha256.clone(),
        preimage_version: PREIMAGE_VERSION.to_owned(),
        alg: key.alg,
        key_id: key.key_id.clone(),
        pubkey_b64: encode_base64(&key.pubkey),
        signature_b64: encode_base64(&signature),
        sealed_at: options.sealed_at.to_owned(),
        signer_note: options.signer_note.map(str::to_owned),
        time_anchor,
    };
    let file = serialize(&seal)?;
    verify_seal_envelope(bundle_input, &file, &DefaultSealVerifier)
        .map_err(|_| IssueError::SelfVerificationFailed)?;
    let report = report("seal", key, &summary, None, preimage_sha256, &file, options);
    Ok(IssuedFile { file, report })
}

/// Check that `prior` is a seal or renewal over the same bundle whose own signature verifies.
fn check_prior_link(summary: &RootDigestSummary, prior: &str) -> Result<(), SealError> {
    if prior.len() > MAX_SEAL_BYTES {
        return Err(SealError::SealTooLarge);
    }
    let value = json::parse(prior).map_err(|_| SealError::InvalidJson)?;
    if value.get("renewal_version").is_some() {
        let renewal = parse_renewal_document(prior)?;
        check_renewal(
            summary,
            prior,
            &renewal.prior_seal_sha256,
            &DefaultSealVerifier,
            None,
        )
        .map(|_| ())
    } else {
        let checked = check_seal_against(summary.clone(), prior)?;
        DefaultSealVerifier.verify(
            checked.seal.alg,
            &checked.pubkey,
            checked.preimage.as_bytes(),
            &checked.signature,
        )
    }
}

/// Sign a renewal seal over `bundle_input` that commits to the exact bytes of `prior` (the
/// original seal file or an earlier renewal file). The prior link must pass structural
/// checks for the same bundle and its own signature must verify in this build.
pub fn issue_renewal(
    bundle_input: &str,
    prior: &str,
    key: &SealKey,
    options: &IssueOptions<'_>,
) -> Result<IssuedFile, IssueError> {
    check_options(options)?;
    let summary = compute_root_digest(bundle_input).map_err(IssueError::Seal)?;
    check_prior_link(&summary, prior).map_err(IssueError::Prior)?;
    let prior_seal_sha256 = seal_file_sha256(prior);
    let preimage = build_renewal_preimage(
        &summary.bundle_sha256,
        &summary.root_digest_sha256,
        &prior_seal_sha256,
        key.alg,
        &key.key_id,
        options.sealed_at,
    );
    let preimage_sha256 = compute_seal_preimage_sha256(&preimage);
    let time_anchor = bind_time_anchor(options, &preimage_sha256)?;
    let signature = key.sign(preimage.as_bytes(), options.ml_dsa_randomness)?;
    let renewal = ArchiveSealRenewal {
        renewal_version: RENEWAL_VERSION.to_owned(),
        bundle_sha256: summary.bundle_sha256.clone(),
        root_digest_sha256: summary.root_digest_sha256.clone(),
        preimage_version: RENEWAL_PREIMAGE_VERSION.to_owned(),
        prior_seal_sha256: prior_seal_sha256.clone(),
        alg: key.alg,
        key_id: key.key_id.clone(),
        pubkey_b64: encode_base64(&key.pubkey),
        signature_b64: encode_base64(&signature),
        sealed_at: options.sealed_at.to_owned(),
        signer_note: options.signer_note.map(str::to_owned),
        time_anchor,
    };
    let file = serialize(&renewal)?;
    check_renewal(
        &summary,
        &file,
        &prior_seal_sha256,
        &DefaultSealVerifier,
        None,
    )
    .map_err(|_| IssueError::SelfVerificationFailed)?;
    let report = report(
        "renewal",
        key,
        &summary,
        Some(prior_seal_sha256),
        preimage_sha256,
        &file,
        options,
    );
    Ok(IssuedFile { file, report })
}

#[cfg(not(target_arch = "wasm32"))]
pub mod files {
    //! Local file handling for key files and issued seals.
    //!
    //! New files are written to a temporary file in the destination directory, flushed, and
    //! then hard-linked into place, so a reader never sees a partial file and an existing file
    //! is never replaced. The output directory must support hard links (most local file
    //! systems do; FAT and exFAT do not).

    use super::MAX_KEY_FILE_BYTES;
    use std::fs::{self, File, OpenOptions};
    use std::io::{ErrorKind, Read, Write};
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicU64, Ordering};
    use zeroize::Zeroizing;

    /// Whether this platform enforces owner-only key file permissions (Unix mode bits).
    pub const OWNER_ONLY_ENFORCED: bool = cfg!(unix);

    static COUNTER: AtomicU64 = AtomicU64::new(0);

    /// Temporary names tried before giving up. A taken name belongs to someone else.
    const TEMPORARY_ATTEMPTS: usize = 8;

    fn temporary_path(path: &Path) -> Result<PathBuf, &'static str> {
        let name = path
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or("invalid_output_path")?;
        let unique = format!(
            ".{name}.{}.{}.tmp",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        );
        Ok(path.with_file_name(unique))
    }

    fn create(path: &Path, owner_only: bool) -> std::io::Result<File> {
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            if owner_only {
                options.mode(0o600);
            }
        }
        #[cfg(not(unix))]
        let _ = owner_only;
        options.open(path)
    }

    /// Fail with `output_exists` when `path` already names anything, including a dangling
    /// link. Checked before any key is generated or anything is signed.
    pub fn ensure_absent(path: &Path) -> Result<(), &'static str> {
        match fs::symlink_metadata(path) {
            Ok(_) => Err("output_exists"),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
            Err(_) => Err("output_unwritable"),
        }
    }

    /// Write `bytes` to a new file at `path` atomically, refusing to replace anything.
    /// With `owner_only`, the file is created with mode 0600 on Unix. On other platforms it
    /// inherits the directory's access control list.
    pub fn write_new(path: &Path, bytes: &[u8], owner_only: bool) -> Result<(), &'static str> {
        ensure_absent(path)?;
        // The temporary name is predictable (process id and a counter). A name that is
        // already taken was not made by this call: a file left by an earlier process with
        // the same id, or one placed there. It is never written through, because the file
        // is created exclusively, and never removed. The next name is tried instead.
        let mut created = None;
        for _ in 0..TEMPORARY_ATTEMPTS {
            let temporary = temporary_path(path)?;
            match create(&temporary, owner_only) {
                Ok(file) => {
                    created = Some((temporary, file));
                    break;
                }
                Err(error) if error.kind() == ErrorKind::AlreadyExists => {}
                Err(_) => return Err("output_unwritable"),
            }
        }
        let Some((temporary, mut file)) = created else {
            return Err("output_unwritable");
        };
        // From here the temporary file is this call's own, so removing it is safe.
        let written = file.write_all(bytes).and_then(|()| file.sync_all());
        drop(file);
        if written.is_err() {
            let _ = fs::remove_file(&temporary);
            return Err("output_unwritable");
        }
        let linked = fs::hard_link(&temporary, path);
        let _ = fs::remove_file(&temporary);
        match linked {
            Ok(()) => {
                #[cfg(unix)]
                if let Some(directory) = path.parent().filter(|dir| !dir.as_os_str().is_empty())
                    && let Ok(directory) = File::open(directory)
                {
                    let _ = directory.sync_all();
                }
                Ok(())
            }
            Err(error) if error.kind() == ErrorKind::AlreadyExists => Err("output_exists"),
            Err(_) => Err("output_unwritable"),
        }
    }

    /// Read a key file. On Unix the file must be a regular file with no group or other
    /// permission bits (for example 0600 or 0400). The contents are zeroized on drop.
    pub fn read_key_file(path: &Path) -> Result<Zeroizing<String>, &'static str> {
        let file = File::open(path).map_err(|_| "key_file_unreadable")?;
        let metadata = file.metadata().map_err(|_| "key_file_unreadable")?;
        if !metadata.is_file() {
            return Err("key_file_unreadable");
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            if metadata.permissions().mode() & 0o077 != 0 {
                return Err("key_file_permissions_too_open");
            }
        }
        let mut bytes = Zeroizing::new(Vec::with_capacity(MAX_KEY_FILE_BYTES + 1));
        file.take((MAX_KEY_FILE_BYTES + 1) as u64)
            .read_to_end(&mut bytes)
            .map_err(|_| "key_file_unreadable")?;
        if bytes.len() > MAX_KEY_FILE_BYTES {
            return Err("key_file_too_large");
        }
        let text = std::str::from_utf8(&bytes).map_err(|_| "invalid_key_file")?;
        Ok(Zeroizing::new(text.to_owned()))
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use std::sync::Mutex;

        /// The temporary names come from one process-wide counter, so these tests take turns.
        static TURN: Mutex<()> = Mutex::new(());

        /// Take the next `count` temporary names `write_new` would use for `path`.
        fn occupy(path: &Path, count: u64) -> Vec<PathBuf> {
            let name = path.file_name().unwrap().to_str().unwrap();
            let next = COUNTER.load(Ordering::Relaxed);
            (next..next + count)
                .map(|counter| {
                    let taken = path
                        .with_file_name(format!(".{name}.{}.{counter}.tmp", std::process::id()));
                    fs::write(&taken, b"someone else's file").unwrap();
                    taken
                })
                .collect()
        }

        #[test]
        fn a_taken_temporary_name_is_left_alone_and_the_next_one_is_used() {
            let _turn = TURN
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let directory = tempfile::tempdir().unwrap();
            let path = directory.path().join("seal.json");
            let taken = occupy(&path, 3);
            assert_eq!(write_new(&path, b"sealed", false), Ok(()));
            assert_eq!(fs::read(&path).unwrap(), b"sealed");
            for file in &taken {
                assert_eq!(fs::read(file).unwrap(), b"someone else's file");
            }
            assert_eq!(fs::read_dir(directory.path()).unwrap().count(), 4);
        }

        #[test]
        fn when_every_temporary_name_is_taken_nothing_is_removed_or_written() {
            let _turn = TURN
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let directory = tempfile::tempdir().unwrap();
            let path = directory.path().join("key.json");
            let taken = occupy(&path, TEMPORARY_ATTEMPTS as u64);
            assert_eq!(write_new(&path, b"secret", true), Err("output_unwritable"));
            assert!(fs::symlink_metadata(&path).is_err());
            for file in &taken {
                assert_eq!(fs::read(file).unwrap(), b"someone else's file");
            }
            assert_eq!(
                fs::read_dir(directory.path()).unwrap().count(),
                TEMPORARY_ATTEMPTS
            );
        }

        #[cfg(unix)]
        #[test]
        fn a_link_at_the_temporary_name_is_neither_followed_nor_removed() {
            let _turn = TURN
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let directory = tempfile::tempdir().unwrap();
            let path = directory.path().join("key.json");
            let victim = directory.path().join("victim.txt");
            fs::write(&victim, b"keep").unwrap();
            let link = occupy(&path, 1).remove(0);
            fs::remove_file(&link).unwrap();
            std::os::unix::fs::symlink(&victim, &link).unwrap();
            assert_eq!(write_new(&path, b"secret", true), Ok(()));
            assert_eq!(fs::read(&victim).unwrap(), b"keep");
            assert!(
                fs::symlink_metadata(&link)
                    .unwrap()
                    .file_type()
                    .is_symlink()
            );
            assert_eq!(fs::read(&path).unwrap(), b"secret");
        }
    }
}
