//! Optional signed-request authentication (`auth.signature`, docs/SIGNED_REQUESTS.md).
//!
//! This module parses the five `X-AgentCiv-*` headers, rebuilds the ten-line
//! `agentciv-commons-req-v1` preimage from host configuration and the request
//! as received, and verifies pure Ed25519 or pure ML-DSA-65 (empty context)
//! against operator-registered public keys. It does not record nonces; the
//! caller consumes the nonce in storage only after verification succeeds.

use axum::http::HeaderMap;
use sha2::{Digest, Sha256};

pub const PREIMAGE_DOMAIN: &str = "agentciv-commons-req-v1";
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
}

impl SignatureAlg {
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "ed25519" => Some(Self::Ed25519),
            "ml-dsa-65" => Some(Self::MlDsa65),
            _ => None,
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Ed25519 => "ed25519",
            Self::MlDsa65 => "ml-dsa-65",
        }
    }

    pub const fn public_key_len(self) -> usize {
        match self {
            Self::Ed25519 => 32,
            Self::MlDsa65 => 1952,
        }
    }

    pub const fn signature_len(self) -> usize {
        match self {
            Self::Ed25519 => 64,
            Self::MlDsa65 => 3309,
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
}

impl RegisteredKey {
    pub fn key_id(&self) -> String {
        key_id(self.alg, &self.public_key)
    }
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

/// The ten preimage lines joined by LF with no trailing newline.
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
    [
        PREIMAGE_DOMAIN,
        method,
        origin,
        world,
        target,
        key_id,
        alg,
        ts,
        nonce,
        raw_body_sha256,
    ]
    .join("\n")
    .into_bytes()
}

/// Why verification failed. Every variant maps to the same
/// `401 authentication_required`; the reason is for tests and logs only.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Failure {
    UnknownKey,
    AlgMismatch,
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

/// Pure Ed25519 with strict verification, or pure ML-DSA-65 with an empty context.
pub fn verify_raw(alg: SignatureAlg, public_key: &[u8], signature: &[u8], message: &[u8]) -> bool {
    match alg {
        SignatureAlg::Ed25519 => {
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
        SignatureAlg::MlDsa65 => {
            use ml_dsa::{EncodedVerifyingKey, MlDsa65, Signature, VerifyingKey};
            let Ok(encoded) = EncodedVerifyingKey::<MlDsa65>::try_from(public_key) else {
                return false;
            };
            let Ok(signature) = Signature::<MlDsa65>::try_from(signature) else {
                return false;
            };
            VerifyingKey::<MlDsa65>::decode(&encoded).verify_with_context(message, b"", &signature)
        }
    }
}

#[cfg(test)]
mod tests;
