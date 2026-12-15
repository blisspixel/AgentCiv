//! Client signing for optional signed HTTP Commons requests (`auth.signature`,
//! `docs/SIGNED_REQUESTS.md`).
//!
//! This module holds the one Rust implementation of the ten-line `agentciv-commons-req-v1`
//! signature base. The loopback Rust host rebuilds its verification preimage with
//! [`RequestPreimage`], the conformance runner signs its cases with it, and the
//! `agentciv-archive sign-request` command signs with a local key file through [`sign_request`].
//!
//! A signature shows only that whoever held the private key authorized these exact request
//! bytes for one world, endpoint, and moment. It is not identity, authority, or truth. Signing
//! never contacts a network: the caller sends the request and its headers itself.

use crate::issue::{IssueError, MlDsaRandomness, SealKey};
use crate::seal::{SealAlgorithm, SealVerifier, encode_base64};
use crate::seal_crypto::DefaultSealVerifier;
use sha2::{Digest, Sha256};
use std::fmt;

/// Domain line, the first line of every request preimage.
pub const REQUEST_PREIMAGE_DOMAIN: &str = "agentciv-commons-req-v1";
/// The algorithm new request keys should use: the RFC 10073 composite.
pub const RECOMMENDED_REQUEST_ALGORITHM: SealAlgorithm = SealAlgorithm::Ed25519MlDsa65;
/// Request signing algorithms, recommended first. SLH-DSA is reserved for offline seals.
pub const REQUEST_ALGORITHMS: [SealAlgorithm; 3] = [
    SealAlgorithm::Ed25519MlDsa65,
    SealAlgorithm::Ed25519,
    SealAlgorithm::MlDsa65,
];
pub const HEADER_KEY_ID: &str = "X-AgentCiv-Key-Id";
pub const HEADER_ALG: &str = "X-AgentCiv-Alg";
pub const HEADER_TS: &str = "X-AgentCiv-Ts";
pub const HEADER_NONCE: &str = "X-AgentCiv-Nonce";
pub const HEADER_SIG: &str = "X-AgentCiv-Sig";
/// The largest `X-AgentCiv-Ts` value: at most 12 decimal digits.
pub const MAX_REQUEST_TIMESTAMP: i64 = 999_999_999_999;
/// Upper bound on a request-target this signer accepts.
pub const MAX_TARGET_BYTES: usize = 8192;
/// Upper bound on a world id this signer accepts.
pub const MAX_WORLD_BYTES: usize = 1024;

/// A request signing failure. Codes are stable snake_case strings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RequestSignError {
    /// Not one uppercase ASCII method name such as `GET` or `POST`.
    InvalidMethod,
    /// Not an absolute `http` or `https` URL with a host, no userinfo, and no fragment.
    InvalidUrl,
    /// Not a canonical lowercase `scheme://host[:port]` origin without a default port.
    InvalidOrigin,
    /// Empty, too long, or containing a control character.
    InvalidWorld,
    /// Not an origin-form target of visible ASCII starting with `/`.
    InvalidTarget,
    InvalidTimestamp,
    /// Not 32 lowercase hexadecimal characters.
    InvalidNonce,
    /// Not 64 lowercase hexadecimal characters.
    InvalidKeyId,
    /// The key's algorithm is not a request signing algorithm in this build.
    UnsupportedAlgorithm,
    /// The signer returned bytes of the wrong length for the algorithm, or failed.
    SigningFailed,
    /// The fresh signature did not verify. No headers are returned.
    SelfVerificationFailed,
    RandomnessUnavailable,
}

impl RequestSignError {
    pub const fn code(self) -> &'static str {
        match self {
            Self::InvalidMethod => "invalid_method",
            Self::InvalidUrl => "invalid_url",
            Self::InvalidOrigin => "invalid_origin",
            Self::InvalidWorld => "invalid_world",
            Self::InvalidTarget => "invalid_target",
            Self::InvalidTimestamp => "invalid_timestamp",
            Self::InvalidNonce => "invalid_nonce",
            Self::InvalidKeyId => "invalid_key_id",
            Self::UnsupportedAlgorithm => "unsupported_algorithm",
            Self::SigningFailed => "signing_failed",
            Self::SelfVerificationFailed => "self_verification_failed",
            Self::RandomnessUnavailable => "randomness_unavailable",
        }
    }
}

impl fmt::Display for RequestSignError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.code())
    }
}

impl std::error::Error for RequestSignError {}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn is_lower_hex(text: &str, len: usize) -> bool {
    text.len() == len
        && text
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

/// 64 lowercase hex SHA-256 of the exact body bytes.
pub fn body_sha256_hex(body: &[u8]) -> String {
    hex(&Sha256::digest(body))
}

/// The ten preimage lines. Values are used exactly as given; [`sign_request_with`] checks
/// them first, and a host builds this only from header values it has already parsed.
#[derive(Clone, Copy, Debug)]
pub struct RequestPreimage<'a> {
    pub method: &'a str,
    pub origin: &'a str,
    pub world: &'a str,
    pub target: &'a str,
    pub key_id: &'a str,
    pub alg: &'a str,
    pub ts: &'a str,
    pub nonce: &'a str,
    pub body_sha256: &'a str,
}

impl RequestPreimage<'_> {
    /// The UTF-8 lines joined by a single line feed, with no trailing newline.
    pub fn to_bytes(&self) -> Vec<u8> {
        [
            REQUEST_PREIMAGE_DOMAIN,
            self.method,
            self.origin,
            self.world,
            self.target,
            self.key_id,
            self.alg,
            self.ts,
            self.nonce,
            self.body_sha256,
        ]
        .join("\n")
        .into_bytes()
    }
}

/// Whether `text` is a canonical origin: lowercase `http` or `https`, a lowercase host
/// (DNS-style, or a bracketed IPv6 literal), an optional port without leading zeros that is
/// not the scheme's default, and nothing after it.
pub fn is_canonical_origin(text: &str) -> bool {
    let (scheme, rest) = if let Some(rest) = text.strip_prefix("https://") {
        ("https", rest)
    } else if let Some(rest) = text.strip_prefix("http://") {
        ("http", rest)
    } else {
        return false;
    };
    let (host, port) = if let Some(inner) = rest.strip_prefix('[') {
        let Some((literal, after)) = inner.split_once(']') else {
            return false;
        };
        if literal.is_empty()
            || !literal
                .bytes()
                .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f' | b':' | b'.'))
            || literal.parse::<std::net::Ipv6Addr>().is_err()
        {
            return false;
        }
        match after {
            "" => (literal, None),
            _ => match after.strip_prefix(':') {
                Some(port) => (literal, Some(port)),
                None => return false,
            },
        }
    } else {
        match rest.split_once(':') {
            Some((host, port)) => (host, Some(port)),
            None => (rest, None),
        }
    };
    if !rest.starts_with('[') {
        let labels_ok = !host.is_empty()
            && !host.ends_with('.')
            && host.split('.').all(|label| {
                !label.is_empty()
                    && label
                        .bytes()
                        .all(|byte| matches!(byte, b'a'..=b'z' | b'0'..=b'9' | b'-'))
            });
        if !labels_ok {
            return false;
        }
    }
    match port {
        None => true,
        Some(port) => {
            let default = if scheme == "https" { "443" } else { "80" };
            !port.is_empty()
                && port.len() <= 5
                && !port.starts_with('0')
                && port.bytes().all(|byte| byte.is_ascii_digit())
                && port.parse::<u32>().is_ok_and(|value| value <= 65535)
                && port != default
        }
    }
}

/// Whether `text` is an origin-form request-target this signer will sign: it starts with
/// `/`, is at most [`MAX_TARGET_BYTES`], and is visible ASCII with no `#`. Visible ASCII means
/// an HTTP client sends these bytes unchanged.
pub fn is_request_target(text: &str) -> bool {
    text.starts_with('/')
        && text.len() <= MAX_TARGET_BYTES
        && text
            .bytes()
            .all(|byte| byte.is_ascii_graphic() && byte != b'#')
}

/// Split an absolute URL into the canonical origin and the request-target a client sends.
///
/// The scheme and host are lowercased and a default port is dropped. The path and query
/// are kept exactly as written, percent-encoding included. An empty path becomes `/`. A URL
/// with userinfo, a fragment, a bare `?`, or bytes an HTTP client would re-encode is refused,
/// because the target signed would then differ from the target sent.
pub fn split_url(url: &str) -> Result<(String, String), RequestSignError> {
    let (scheme, rest) = url.split_once("://").ok_or(RequestSignError::InvalidUrl)?;
    let scheme = scheme.to_ascii_lowercase();
    if scheme != "http" && scheme != "https" {
        return Err(RequestSignError::InvalidUrl);
    }
    if url.contains('#') {
        return Err(RequestSignError::InvalidUrl);
    }
    let split = rest.find(['/', '?']).unwrap_or(rest.len());
    let (authority, remainder) = rest.split_at(split);
    if authority.is_empty() || authority.contains('@') {
        return Err(RequestSignError::InvalidUrl);
    }
    let authority = authority.to_ascii_lowercase();
    let default_port = if scheme == "https" { "443" } else { "80" };
    let (host_part, port_part) = if let Some(inner) = authority.strip_prefix('[') {
        let Some((literal, after)) = inner.split_once(']') else {
            return Err(RequestSignError::InvalidUrl);
        };
        if after.is_empty() {
            (format!("[{literal}]"), None)
        } else if let Some(port) = after.strip_prefix(':') {
            (format!("[{literal}]"), Some(port))
        } else {
            return Err(RequestSignError::InvalidUrl);
        }
    } else if let Some((host, port)) = authority.split_once(':') {
        if port.contains(':') {
            return Err(RequestSignError::InvalidUrl);
        }
        (host.to_owned(), Some(port))
    } else {
        (authority.clone(), None)
    };
    let canonical_authority = match port_part {
        Some(port) if port == default_port => host_part,
        Some(port) => format!("{host_part}:{port}"),
        None => host_part,
    };
    let origin = format!("{scheme}://{canonical_authority}");
    if !is_canonical_origin(&origin) {
        return Err(RequestSignError::InvalidUrl);
    }
    let target = if remainder.starts_with('/') {
        remainder.to_owned()
    } else {
        format!("/{remainder}")
    };
    if target.ends_with('?') || !is_request_target(&target) {
        return Err(RequestSignError::InvalidUrl);
    }
    Ok((origin, target))
}

/// The request a client is about to send, before it is signed.
#[derive(Clone, Copy, Debug)]
pub struct UnsignedRequest<'a> {
    /// Uppercase method as sent.
    pub method: &'a str,
    /// The host's `authentication.signature.canonical_origin`.
    pub origin: &'a str,
    /// The world descriptor `id`.
    pub world: &'a str,
    /// The request-target as sent: path, then `?` and the query when there is one.
    pub target: &'a str,
    /// The exact body bytes on the wire; empty for `GET`.
    pub body: &'a [u8],
}

impl UnsignedRequest<'_> {
    fn check(&self) -> Result<(), RequestSignError> {
        if self.method.is_empty()
            || self.method.len() > 16
            || !self.method.bytes().all(|byte| byte.is_ascii_uppercase())
        {
            return Err(RequestSignError::InvalidMethod);
        }
        if !is_canonical_origin(self.origin) {
            return Err(RequestSignError::InvalidOrigin);
        }
        if self.world.is_empty()
            || self.world.len() > MAX_WORLD_BYTES
            || self.world.chars().any(char::is_control)
        {
            return Err(RequestSignError::InvalidWorld);
        }
        if !is_request_target(self.target) {
            return Err(RequestSignError::InvalidTarget);
        }
        Ok(())
    }
}

/// The five signature headers, in the order the contract lists them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SignedRequestHeaders {
    pub key_id: String,
    pub alg: String,
    pub ts: String,
    pub nonce: String,
    pub signature_b64: String,
}

impl SignedRequestHeaders {
    /// `(name, value)` pairs to add to the request. Send no `Authorization` header with them.
    pub fn pairs(&self) -> [(&'static str, &str); 5] {
        [
            (HEADER_KEY_ID, self.key_id.as_str()),
            (HEADER_ALG, self.alg.as_str()),
            (HEADER_TS, self.ts.as_str()),
            (HEADER_NONCE, self.nonce.as_str()),
            (HEADER_SIG, self.signature_b64.as_str()),
        ]
    }
}

/// Whether `alg` can sign requests.
pub fn is_request_algorithm(alg: SealAlgorithm) -> bool {
    REQUEST_ALGORITHMS.contains(&alg)
}

/// Check the request, build the preimage, sign it with `sign`, and return the headers.
///
/// `sign` receives the exact preimage bytes and returns the raw signature: 64 bytes for
/// `ed25519`, 3,309 for `ml-dsa-65`, and 3,373 for `ed25519+ml-dsa-65` (the ML-DSA-65
/// signature, then the Ed25519 one). This lets a caller sign with any key store. It does
/// not verify the result; [`sign_request`] does.
pub fn sign_request_with(
    request: &UnsignedRequest<'_>,
    alg: SealAlgorithm,
    key_id: &str,
    ts: i64,
    nonce: &str,
    sign: impl FnOnce(&[u8]) -> Result<Vec<u8>, RequestSignError>,
) -> Result<(SignedRequestHeaders, Vec<u8>), RequestSignError> {
    request.check()?;
    if !is_request_algorithm(alg) {
        return Err(RequestSignError::UnsupportedAlgorithm);
    }
    if !is_lower_hex(key_id, 64) {
        return Err(RequestSignError::InvalidKeyId);
    }
    if !(0..=MAX_REQUEST_TIMESTAMP).contains(&ts) {
        return Err(RequestSignError::InvalidTimestamp);
    }
    if !is_lower_hex(nonce, 32) {
        return Err(RequestSignError::InvalidNonce);
    }
    let ts = ts.to_string();
    let body_sha256 = body_sha256_hex(request.body);
    let preimage = RequestPreimage {
        method: request.method,
        origin: request.origin,
        world: request.world,
        target: request.target,
        key_id,
        alg: alg.as_str(),
        ts: &ts,
        nonce,
        body_sha256: &body_sha256,
    }
    .to_bytes();
    let signature = sign(&preimage)?;
    if signature.len() != alg.signature_len() {
        return Err(RequestSignError::SigningFailed);
    }
    Ok((
        SignedRequestHeaders {
            key_id: key_id.to_owned(),
            alg: alg.as_str().to_owned(),
            ts,
            nonce: nonce.to_owned(),
            signature_b64: encode_base64(&signature),
        },
        preimage,
    ))
}

/// Sign a request with a local key file's key and check the signature before returning it.
///
/// ML-DSA-65 and the ML-DSA-65 half of a composite use hedged FIPS 204 signing, so two
/// signatures over one preimage differ; Ed25519 is deterministic. `ed25519` works in every
/// build; the other two need the `pq-seal` feature, which release binaries have.
pub fn sign_request(
    key: &SealKey,
    request: &UnsignedRequest<'_>,
    ts: i64,
    nonce: &str,
) -> Result<SignedRequestHeaders, RequestSignError> {
    sign_request_using(key, request, ts, nonce, MlDsaRandomness::Hedged)
}

/// [`sign_request`] with a chosen ML-DSA randomness. Only tests reproducing recorded vectors
/// use [`MlDsaRandomness::ZeroForTestVectors`].
pub fn sign_request_using(
    key: &SealKey,
    request: &UnsignedRequest<'_>,
    ts: i64,
    nonce: &str,
    randomness: MlDsaRandomness,
) -> Result<SignedRequestHeaders, RequestSignError> {
    let alg = key.alg();
    let (headers, preimage) =
        sign_request_with(request, alg, key.key_id(), ts, nonce, |preimage| {
            key.sign(preimage, randomness).map_err(|error| match error {
                IssueError::UnsupportedAlgorithm => RequestSignError::UnsupportedAlgorithm,
                IssueError::RandomnessUnavailable => RequestSignError::RandomnessUnavailable,
                _ => RequestSignError::SigningFailed,
            })
        })?;
    let signature = crate::decode_base64_canonical(&headers.signature_b64)
        .map_err(|_| RequestSignError::SelfVerificationFailed)?;
    DefaultSealVerifier
        .verify(alg, key.pubkey(), &preimage, &signature)
        .map_err(|_| RequestSignError::SelfVerificationFailed)?;
    Ok(headers)
}

/// A new 128-bit nonce from the operating system CSPRNG, as 32 lowercase hex characters.
#[cfg(not(target_arch = "wasm32"))]
pub fn fresh_nonce() -> Result<String, RequestSignError> {
    let mut bytes = [0_u8; 16];
    getrandom::fill(&mut bytes).map_err(|_| RequestSignError::RandomnessUnavailable)?;
    Ok(hex(&bytes))
}
