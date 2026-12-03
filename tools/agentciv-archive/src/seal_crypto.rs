//! Cryptographic signature verification for detached archive root seals.
//!
//! The default build verifies `ed25519` seals with `ed25519-dalek` `verify_strict`.
//! The opt-in `pq-seal` cargo feature adds FIPS 204 ML-DSA-65 (`ml-dsa-65`), the
//! RFC 10073 composite `id-MLDSA65-Ed25519-SHA512` (`ed25519+ml-dsa-65`), and FIPS 205
//! SLH-DSA-SHA2-128s (`slh-dsa-sha2-128s`, pure, through the `fips205` crate). Without that
//! feature, verification of those three algorithms returns `unsupported_algorithm`.
//!
//! A successful verification shows only that the holder of the private key matching the
//! public key produced a signature over the exact preimage bytes. It does not establish
//! truth, time, real-world identity, copying permission, or authority.

use crate::seal::{SealAlgorithm, SealError, SealVerifier};
use sha2::{Digest, Sha512};

/// RFC 10073 Section 2.2 fixed prefix: ASCII `CompositeAlgorithmSignatures2025`.
pub const COMPOSITE_PREFIX: &[u8] = b"CompositeAlgorithmSignatures2025";
/// RFC 10073 Section 6 label for `id-MLDSA65-Ed25519-SHA512`.
pub const COMPOSITE_LABEL_MLDSA65_ED25519_SHA512: &[u8] = b"COMPSIG-MLDSA65-Ed25519-SHA512";
/// Maximum application context length permitted by RFC 10073 and FIPS 204.
pub const MAX_CONTEXT_BYTES: usize = 255;
/// ML-DSA-65 public key length in the composite layout (first component).
pub const COMPOSITE_MLDSA65_PUBKEY_BYTES: usize = 1952;
/// ML-DSA-65 signature length in the composite layout (first component).
pub const COMPOSITE_MLDSA65_SIGNATURE_BYTES: usize = 3309;
/// Whether this build includes the opt-in `pq-seal` verifiers.
pub const PQ_SEAL_ENABLED: bool = cfg!(feature = "pq-seal");

/// Build the RFC 10073 message representative
/// `M' = Prefix || Label || len(ctx) || ctx || SHA-512(M)` for `id-MLDSA65-Ed25519-SHA512`.
pub fn composite_message_representative(
    message: &[u8],
    ctx: &[u8],
) -> std::result::Result<Vec<u8>, SealError> {
    let ctx_len = u8::try_from(ctx.len()).map_err(|_| SealError::InvalidContextLength)?;
    let mut representative = Vec::with_capacity(
        COMPOSITE_PREFIX.len() + COMPOSITE_LABEL_MLDSA65_ED25519_SHA512.len() + 1 + ctx.len() + 64,
    );
    representative.extend_from_slice(COMPOSITE_PREFIX);
    representative.extend_from_slice(COMPOSITE_LABEL_MLDSA65_ED25519_SHA512);
    representative.push(ctx_len);
    representative.extend_from_slice(ctx);
    representative.extend_from_slice(&Sha512::digest(message));
    Ok(representative)
}

/// Verify a raw 64-byte Ed25519 signature with `ed25519-dalek` `verify_strict`
/// (RFC 8032 Ed25519, rejecting small-order public keys and `R` values and non-canonical `S`).
pub fn verify_ed25519(
    pubkey: &[u8],
    message: &[u8],
    signature: &[u8],
) -> std::result::Result<(), SealError> {
    let pubkey: &[u8; 32] = pubkey
        .try_into()
        .map_err(|_| SealError::InvalidPubkeyLength)?;
    let signature: &[u8; 64] = signature
        .try_into()
        .map_err(|_| SealError::InvalidSignatureLength)?;
    let key = ed25519_dalek::VerifyingKey::from_bytes(pubkey)
        .map_err(|_| SealError::MalformedPublicKey)?;
    let signature = ed25519_dalek::Signature::from_bytes(signature);
    key.verify_strict(message, &signature)
        .map_err(|_| SealError::CryptographicVerificationFailed)
}

/// Verify a FIPS 204 pure ML-DSA-65 signature with application context `ctx`.
#[cfg(feature = "pq-seal")]
pub fn verify_ml_dsa_65(
    pubkey: &[u8],
    message: &[u8],
    ctx: &[u8],
    signature: &[u8],
) -> std::result::Result<(), SealError> {
    use ml_dsa::{EncodedVerifyingKey, MlDsa65, Signature, VerifyingKey};
    if ctx.len() > MAX_CONTEXT_BYTES {
        return Err(SealError::InvalidContextLength);
    }
    let encoded = EncodedVerifyingKey::<MlDsa65>::try_from(pubkey)
        .map_err(|_| SealError::InvalidPubkeyLength)?;
    if signature.len() != SealAlgorithm::MlDsa65.signature_len() {
        return Err(SealError::InvalidSignatureLength);
    }
    let key = VerifyingKey::<MlDsa65>::decode(&encoded);
    let signature = Signature::<MlDsa65>::try_from(signature)
        .map_err(|_| SealError::CryptographicVerificationFailed)?;
    if key.verify_with_context(message, ctx, &signature) {
        Ok(())
    } else {
        Err(SealError::CryptographicVerificationFailed)
    }
}

/// Verify an RFC 10073 `id-MLDSA65-Ed25519-SHA512` composite signature.
///
/// `pubkey` is `mldsaPK (1952 B) || ed25519PK (32 B)` and `signature` is
/// `mldsaSig (3309 B) || ed25519Sig (64 B)`. Both components must verify over
/// `M'`; ML-DSA-65 is called with `ctx = Label`. Any component failure returns the single
/// `cryptographic_verification_failed` code without naming the failing component.
#[cfg(feature = "pq-seal")]
pub fn verify_composite_mldsa65_ed25519(
    pubkey: &[u8],
    message: &[u8],
    ctx: &[u8],
    signature: &[u8],
) -> std::result::Result<(), SealError> {
    if pubkey.len() != SealAlgorithm::Ed25519MlDsa65.pubkey_len() {
        return Err(SealError::InvalidPubkeyLength);
    }
    if signature.len() != SealAlgorithm::Ed25519MlDsa65.signature_len() {
        return Err(SealError::InvalidSignatureLength);
    }
    let representative = composite_message_representative(message, ctx)?;
    let (mldsa_pk, ed25519_pk) = pubkey.split_at(COMPOSITE_MLDSA65_PUBKEY_BYTES);
    let (mldsa_sig, ed25519_sig) = signature.split_at(COMPOSITE_MLDSA65_SIGNATURE_BYTES);
    let mldsa = verify_ml_dsa_65(
        mldsa_pk,
        &representative,
        COMPOSITE_LABEL_MLDSA65_ED25519_SHA512,
        mldsa_sig,
    );
    let ed25519 = verify_ed25519(ed25519_pk, &representative, ed25519_sig);
    match (mldsa, ed25519) {
        (Ok(()), Ok(())) => Ok(()),
        _ => Err(SealError::CryptographicVerificationFailed),
    }
}

/// Verify a FIPS 205 pure SLH-DSA-SHA2-128s signature (Algorithm 24 `slh_verify`) with
/// application context `ctx`.
///
/// `pubkey` is the 32-byte FIPS 205 public key `PK.seed || PK.root` and `signature` the
/// 7856-byte FIPS 205 signature. Any 32-byte value decodes as a public key, so a wrong key
/// fails as `cryptographic_verification_failed`.
#[cfg(feature = "pq-seal")]
pub fn verify_slh_dsa_sha2_128s(
    pubkey: &[u8],
    message: &[u8],
    ctx: &[u8],
    signature: &[u8],
) -> std::result::Result<(), SealError> {
    use fips205::slh_dsa_sha2_128s::{PK_LEN, PublicKey, SIG_LEN};
    use fips205::traits::{SerDes, Verifier};
    if ctx.len() > MAX_CONTEXT_BYTES {
        return Err(SealError::InvalidContextLength);
    }
    let pubkey: [u8; PK_LEN] = pubkey
        .try_into()
        .map_err(|_| SealError::InvalidPubkeyLength)?;
    let signature: &[u8; SIG_LEN] = signature
        .try_into()
        .map_err(|_| SealError::InvalidSignatureLength)?;
    let key = PublicKey::try_from_bytes(pubkey).map_err(|_| SealError::MalformedPublicKey)?;
    if key.verify(message, signature, ctx) {
        Ok(())
    } else {
        Err(SealError::CryptographicVerificationFailed)
    }
}

/// Default seal verifier dispatching on [`SealAlgorithm`].
///
/// Seals use an empty application context for `ml-dsa-65`, `ed25519+ml-dsa-65`, and
/// `slh-dsa-sha2-128s`; the signed preimage already carries its own version line.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DefaultSealVerifier;

impl SealVerifier for DefaultSealVerifier {
    fn verify(
        &self,
        alg: SealAlgorithm,
        pubkey: &[u8],
        preimage: &[u8],
        signature: &[u8],
    ) -> std::result::Result<(), SealError> {
        match alg {
            SealAlgorithm::Ed25519 => verify_ed25519(pubkey, preimage, signature),
            #[cfg(feature = "pq-seal")]
            SealAlgorithm::MlDsa65 => verify_ml_dsa_65(pubkey, preimage, b"", signature),
            #[cfg(feature = "pq-seal")]
            SealAlgorithm::Ed25519MlDsa65 => {
                verify_composite_mldsa65_ed25519(pubkey, preimage, b"", signature)
            }
            #[cfg(feature = "pq-seal")]
            SealAlgorithm::SlhDsaSha2_128s => {
                verify_slh_dsa_sha2_128s(pubkey, preimage, b"", signature)
            }
            #[cfg(not(feature = "pq-seal"))]
            SealAlgorithm::MlDsa65
            | SealAlgorithm::Ed25519MlDsa65
            | SealAlgorithm::SlhDsaSha2_128s => Err(SealError::UnsupportedAlgorithm),
        }
    }
}
