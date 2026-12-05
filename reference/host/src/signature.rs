//! Optional signed-request authentication (`auth.signature`, docs/SIGNED_REQUESTS.md).
//!
//! This module parses the five `X-AgentCiv-*` headers, rebuilds the ten-line
//! `agentciv-commons-req-v1` preimage from host configuration and the request
//! as received, and verifies pure Ed25519, pure ML-DSA-65 (empty context), or
//! the RFC 10073 composite `id-MLDSA65-Ed25519-SHA512` (`ed25519+ml-dsa-65`,
//! empty application context) against operator-registered public keys. It does
//! not record nonces; the caller consumes the nonce in storage only after
//! verification succeeds.
//!
//! The composite framing follows `agentciv-archive`'s `seal_crypto` module
//! constant for constant; both use the same `ed25519-dalek` and `ml-dsa`
//! verifiers, and tests check each against the other's vectors.

use axum::http::HeaderMap;
use sha2::{Digest, Sha256, Sha512};

pub mod self_test;

pub use agentciv_archive::request_signing::REQUEST_PREIMAGE_DOMAIN as PREIMAGE_DOMAIN;
pub const CLOCK_SKEW_SECONDS: i64 = 300;
pub const NONCE_TTL_SECONDS: i64 = 600;

const HEADERS: [&str; 5] = [
    "x-agentciv-key-id",
    "x-agentciv-alg",
    "x-agentciv-ts",
    "x-agentciv-nonce",
    "x-agentciv-sig",
];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SignatureAlg {
    Ed25519,
    MlDsa65,
    /// RFC 10073 `id-MLDSA65-Ed25519-SHA512`: both components must verify.
    Ed25519MlDsa65,
}

/// RFC 10073 Section 2.2 fixed prefix.
pub const COMPOSITE_PREFIX: &[u8] = b"CompositeAlgorithmSignatures2025";
/// RFC 10073 Section 6 label for `id-MLDSA65-Ed25519-SHA512`. It is also the
/// FIPS 204 context passed to the ML-DSA-65 component.
pub const COMPOSITE_LABEL: &[u8] = b"COMPSIG-MLDSA65-Ed25519-SHA512";
const MLDSA65_PUBLIC_KEY_LEN: usize = 1952;
const MLDSA65_SIGNATURE_LEN: usize = 3309;

impl SignatureAlg {
    pub const ALL: [Self; 3] = [Self::Ed25519, Self::MlDsa65, Self::Ed25519MlDsa65];

    pub fn parse(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|alg| alg.as_str() == value)
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Ed25519 => "ed25519",
            Self::MlDsa65 => "ml-dsa-65",
            Self::Ed25519MlDsa65 => "ed25519+ml-dsa-65",
        }
    }

    pub const fn public_key_len(self) -> usize {
        match self {
            Self::Ed25519 => 32,
            Self::MlDsa65 => MLDSA65_PUBLIC_KEY_LEN,
            Self::Ed25519MlDsa65 => MLDSA65_PUBLIC_KEY_LEN + 32,
        }
    }

    pub const fn signature_len(self) -> usize {
        match self {
            Self::Ed25519 => 64,
            Self::MlDsa65 => MLDSA65_SIGNATURE_LEN,
            Self::Ed25519MlDsa65 => MLDSA65_SIGNATURE_LEN + 64,
        }
    }
}

/// A public key the operator registered for one principal. A key is a
/// pseudonym bound by configuration, not an identity proof.
#[derive(Clone, Debug)]
pub struct RegisteredKey {
    pub principal: String,
    pub alg: SignatureAlg,
    pub public_key: Vec<u8>,
    /// Optional last second, as Unix time on the host clock, at which this key
    /// is accepted. A later request signed by it fails like any other key.
    pub not_after: Option<i64>,
}

impl RegisteredKey {
    pub fn key_id(&self) -> String {
        key_id(self.alg, &self.public_key)
    }
}

/// Parse a key's `not_after`: RFC 3339 in UTC, exactly `YYYY-MM-DDTHH:MM:SSZ`,
/// from 1970 on. Fractional seconds, offsets, lowercase separators, and leap
/// seconds are refused so both local hosts read one value the same way.
pub fn parse_not_after(text: &str) -> Option<i64> {
    let bytes = text.as_bytes();
    if bytes.len() != 20 {
        return None;
    }
    for (index, byte) in bytes.iter().enumerate() {
        let expected = match index {
            4 | 7 => Some(b'-'),
            10 => Some(b'T'),
            13 | 16 => Some(b':'),
            19 => Some(b'Z'),
            _ => None,
        };
        match expected {
            Some(separator) if *byte != separator => return None,
            None if !byte.is_ascii_digit() => return None,
            _ => {}
        }
    }
    let number = |start: usize, end: usize| text[start..end].parse::<i64>().ok();
    let (year, month, day) = (number(0, 4)?, number(5, 7)?, number(8, 10)?);
    let (hour, minute, second) = (number(11, 13)?, number(14, 16)?, number(17, 19)?);
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let month_days = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => return None,
    };
    if year < 1970 || day < 1 || day > month_days || hour > 23 || minute > 59 || second > 59 {
        return None;
    }
    // Days since 1970-01-01 in the proleptic Gregorian calendar.
    let shifted = if month <= 2 { year - 1 } else { year };
    let era = shifted.div_euclid(400);
    let year_of_era = shifted - era * 400;
    let day_of_year = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    let days = era * 146_097 + day_of_era - 719_468;
    Some(days * 86_400 + hour * 3_600 + minute * 60 + second)
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// The shipped key identifier: lowercase hex SHA-256(alg ":" public key).
pub fn key_id(alg: SignatureAlg, public_key: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(alg.as_str().as_bytes());
    hasher.update(b":");
    hasher.update(public_key);
    hex(&hasher.finalize())
}

/// Whether raw public key bytes have the right length and decode for `alg`.
pub fn public_key_is_valid(alg: SignatureAlg, public_key: &[u8]) -> bool {
    if public_key.len() != alg.public_key_len() {
        return false;
    }
    match alg {
        SignatureAlg::Ed25519 => <&[u8; 32]>::try_from(public_key)
            .ok()
            .is_some_and(|bytes| ed25519_dalek::VerifyingKey::from_bytes(bytes).is_ok()),
        SignatureAlg::MlDsa65 => {
            ml_dsa::EncodedVerifyingKey::<ml_dsa::MlDsa65>::try_from(public_key).is_ok()
        }
        SignatureAlg::Ed25519MlDsa65 => {
            let (ml_dsa, ed25519) = public_key.split_at(MLDSA65_PUBLIC_KEY_LEN);
            public_key_is_valid(SignatureAlg::MlDsa65, ml_dsa)
                && public_key_is_valid(SignatureAlg::Ed25519, ed25519)
        }
    }
}

const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

pub fn b64_encode(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b = [
            chunk[0],
            chunk.get(1).copied().unwrap_or(0),
            chunk.get(2).copied().unwrap_or(0),
        ];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        for (index, shift) in [18, 12, 6, 0].into_iter().enumerate() {
            if index <= chunk.len() {
                out.push(char::from(ALPHABET[((n >> shift) & 0x3f) as usize]));
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// Decode standard padded base64 only when re-encoding gives the same text.
pub fn canonical_b64decode(text: &str) -> Option<Vec<u8>> {
    if text.is_empty() || !text.len().is_multiple_of(4) {
        return None;
    }
    let padding = text.bytes().rev().take_while(|byte| *byte == b'=').count();
    if padding > 2 {
        return None;
    }
    let mut values = Vec::with_capacity(text.len());
    for byte in text.bytes().take(text.len() - padding) {
        let value = ALPHABET.iter().position(|candidate| *candidate == byte)?;
        values.push(value as u32);
    }
    let mut out = Vec::with_capacity(text.len() / 4 * 3);
    for chunk in values.chunks(4) {
        let mut n = 0u32;
        for (index, value) in chunk.iter().enumerate() {
            n |= value << (18 - 6 * index);
        }
        let bytes = [(n >> 16) as u8, (n >> 8) as u8, n as u8];
        out.extend_from_slice(&bytes[..chunk.len() - 1]);
    }
    (b64_encode(&out) == text).then_some(out)
}

fn is_lower_hex(text: &str, len: usize) -> bool {
    text.len() == len
        && text
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

fn parse_timestamp(text: &str) -> Option<i64> {
    let digits = !text.is_empty()
        && text.len() <= 12
        && text.bytes().all(|byte| byte.is_ascii_digit())
        && (text == "0" || !text.starts_with('0'));
    if digits { text.parse().ok() } else { None }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SignedHeaders {
    pub key_id: String,
    pub alg: SignatureAlg,
    pub ts: String,
    pub ts_unix: i64,
    pub nonce: String,
    pub signature: Vec<u8>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum HeaderOutcome {
    /// No signature header: bearer authentication applies.
    Unsigned,
    /// `Authorization` and a signature header together: `400 ambiguous_credentials`.
    Ambiguous,
    /// A signature header missing, repeated, or malformed: `400 invalid_signature_headers`.
    Malformed,
    Signed(SignedHeaders),
}

/// Classify a request's credentials without reading its body.
pub fn classify(headers: &HeaderMap) -> HeaderOutcome {
    let values: Vec<Vec<&axum::http::HeaderValue>> = HEADERS
        .iter()
        .map(|name| headers.get_all(*name).iter().collect())
        .collect();
    if values.iter().all(Vec::is_empty) {
        return HeaderOutcome::Unsigned;
    }
    if headers.contains_key(axum::http::header::AUTHORIZATION) {
        return HeaderOutcome::Ambiguous;
    }
    let mut texts = Vec::with_capacity(HEADERS.len());
    for found in &values {
        let [value] = found.as_slice() else {
            return HeaderOutcome::Malformed;
        };
        let Ok(text) = value.to_str() else {
            return HeaderOutcome::Malformed;
        };
        texts.push(text.trim_matches([' ', '\t']));
    }
    let [key_id, alg, ts, nonce, sig] = [texts[0], texts[1], texts[2], texts[3], texts[4]];
    let Some(alg) = SignatureAlg::parse(alg) else {
        return HeaderOutcome::Malformed;
    };
    let Some(ts_unix) = parse_timestamp(ts) else {
        return HeaderOutcome::Malformed;
    };
    if !is_lower_hex(key_id, 64) || !is_lower_hex(nonce, 32) {
        return HeaderOutcome::Malformed;
    }
    match canonical_b64decode(sig) {
        Some(signature) if signature.len() == alg.signature_len() => {
            HeaderOutcome::Signed(SignedHeaders {
                key_id: key_id.to_owned(),
                alg,
                ts: ts.to_owned(),
                ts_unix,
                nonce: nonce.to_owned(),
                signature,
            })
        }
        _ => HeaderOutcome::Malformed,
    }
}

/// The ten preimage lines joined by LF with no trailing newline, built by the one Rust
/// implementation of the signature base in `agentciv_archive::request_signing`.
#[allow(clippy::too_many_arguments)]
pub fn preimage(
    method: &str,
    origin: &str,
    world: &str,
    target: &str,
    key_id: &str,
    alg: &str,
    ts: &str,
    nonce: &str,
    raw_body_sha256: &str,
) -> Vec<u8> {
    agentciv_archive::request_signing::RequestPreimage {
        method,
        origin,
        world,
        target,
        key_id,
        alg,
        ts,
        nonce,
        body_sha256: raw_body_sha256,
    }
    .to_bytes()
}

/// Why verification failed. Every variant maps to the same
/// `401 authentication_required`; the reason is for tests and logs only.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Failure {
    UnknownKey,
    AlgMismatch,
    KeyExpired,
    TimestampSkew,
    SignatureInvalid,
}

pub struct Verifier<'a> {
    pub origin: &'a str,
    pub world: &'a str,
    pub keys: &'a [RegisteredKey],
}

impl Verifier<'_> {
    /// Verify a parsed signed request against the request as received. The
    /// nonce is not checked here.
    pub fn verify(
        &self,
        signed: &SignedHeaders,
        method: &str,
        target: &str,
        body: &[u8],
        now_unix: i64,
    ) -> Result<&RegisteredKey, Failure> {
        let key = self
            .keys
            .iter()
            .find(|key| key.key_id() == signed.key_id)
            .ok_or(Failure::UnknownKey)?;
        if key.alg != signed.alg {
            return Err(Failure::AlgMismatch);
        }
        // Expiry reads the host clock, never the signer's `X-AgentCiv-Ts`.
        if key.not_after.is_some_and(|limit| now_unix > limit) {
            return Err(Failure::KeyExpired);
        }
        if now_unix.abs_diff(signed.ts_unix) > CLOCK_SKEW_SECONDS.unsigned_abs() {
            return Err(Failure::TimestampSkew);
        }
        let message = preimage(
            method,
            self.origin,
            self.world,
            target,
            &signed.key_id,
            signed.alg.as_str(),
            &signed.ts,
            &signed.nonce,
            &hex(&Sha256::digest(body)),
        );
        if verify_raw(key.alg, &key.public_key, &signed.signature, &message) {
            Ok(key)
        } else {
            Err(Failure::SignatureInvalid)
        }
    }
}

/// RFC 10073 message representative
/// `M' = Prefix || Label || len(ctx) || ctx || SHA-512(M)` for `id-MLDSA65-Ed25519-SHA512`.
/// Signed requests always pass an empty application context.
pub fn composite_message_representative(message: &[u8], ctx: &[u8]) -> Option<Vec<u8>> {
    let ctx_len = u8::try_from(ctx.len()).ok()?;
    let mut representative =
        Vec::with_capacity(COMPOSITE_PREFIX.len() + COMPOSITE_LABEL.len() + 1 + ctx.len() + 64);
    representative.extend_from_slice(COMPOSITE_PREFIX);
    representative.extend_from_slice(COMPOSITE_LABEL);
    representative.push(ctx_len);
    representative.extend_from_slice(ctx);
    representative.extend_from_slice(&Sha512::digest(message));
    Some(representative)
}

fn verify_ed25519(public_key: &[u8], signature: &[u8], message: &[u8]) -> bool {
    let (Ok(public_key), Ok(signature)) = (
        <&[u8; 32]>::try_from(public_key),
        <&[u8; 64]>::try_from(signature),
    ) else {
        return false;
    };
    let Ok(key) = ed25519_dalek::VerifyingKey::from_bytes(public_key) else {
        return false;
    };
    key.verify_strict(message, &ed25519_dalek::Signature::from_bytes(signature))
        .is_ok()
}

fn verify_ml_dsa_65(public_key: &[u8], signature: &[u8], message: &[u8], ctx: &[u8]) -> bool {
    use ml_dsa::{EncodedVerifyingKey, MlDsa65, Signature, VerifyingKey};
    let Ok(encoded) = EncodedVerifyingKey::<MlDsa65>::try_from(public_key) else {
        return false;
    };
    let Ok(signature) = Signature::<MlDsa65>::try_from(signature) else {
        return false;
    };
    VerifyingKey::<MlDsa65>::decode(&encoded).verify_with_context(message, ctx, &signature)
}

/// Verify an RFC 10073 `id-MLDSA65-Ed25519-SHA512` signature with application
/// context `ctx`. The public key is the ML-DSA-65 key followed by the Ed25519
/// key, and the signature is the ML-DSA-65 signature followed by the Ed25519
/// signature. Both components are checked over `M'`, ML-DSA-65 with
/// `context = Label`, and both must pass; no result says which one failed.
pub fn verify_composite(public_key: &[u8], signature: &[u8], message: &[u8], ctx: &[u8]) -> bool {
    let alg = SignatureAlg::Ed25519MlDsa65;
    if public_key.len() != alg.public_key_len() || signature.len() != alg.signature_len() {
        return false;
    }
    let Some(representative) = composite_message_representative(message, ctx) else {
        return false;
    };
    let (ml_dsa_key, ed25519_key) = public_key.split_at(MLDSA65_PUBLIC_KEY_LEN);
    let (ml_dsa_sig, ed25519_sig) = signature.split_at(MLDSA65_SIGNATURE_LEN);
    let ml_dsa = verify_ml_dsa_65(ml_dsa_key, ml_dsa_sig, &representative, COMPOSITE_LABEL);
    let ed25519 = verify_ed25519(ed25519_key, ed25519_sig, &representative);
    ml_dsa & ed25519
}

/// Pure Ed25519 with strict verification, pure ML-DSA-65 with an empty
/// context, or the RFC 10073 composite with an empty application context.
pub fn verify_raw(alg: SignatureAlg, public_key: &[u8], signature: &[u8], message: &[u8]) -> bool {
    match alg {
        SignatureAlg::Ed25519 => verify_ed25519(public_key, signature, message),
        SignatureAlg::MlDsa65 => verify_ml_dsa_65(public_key, signature, message, b""),
        SignatureAlg::Ed25519MlDsa65 => verify_composite(public_key, signature, message, b""),
    }
}

#[cfg(test)]
mod tests;
