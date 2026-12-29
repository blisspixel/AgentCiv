//! Request signing (`auth.signature` / `agentciv-commons-req-v1`), Town Square BBS preimages
//! (`agentciv-bbs-v1`), RFC 4648 short key fingerprints, and Hashcash PoW verification helpers.

use agentciv_archive::issue::files::read_key_file;
use agentciv_archive::issue::{SealKey, parse_algorithm};
use agentciv_archive::request_signing::{
    REQUEST_PREIMAGE_DOMAIN, SignedRequestHeaders, UnsignedRequest, fresh_nonce,
    is_request_algorithm, sign_request, split_url,
};
use agentciv_archive::{
    DefaultSealVerifier, PQ_SEAL_ENABLED, SealAlgorithm, SealVerifier, decode_base64_canonical,
};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::path::Path;

pub const BBS_PREIMAGE_DOMAIN: &str = "agentciv-bbs-v1";
pub const SHORT_FINGERPRINT_LENGTH: usize = 12;

/// Request-signing parameters advertised in `/.well-known/agentciv`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SignatureOffer {
    pub canonical_origin: String,
    pub algorithms: Vec<String>,
    pub clock_skew_seconds: Option<i64>,
}

/// Extract an `auth.signature` offer from a world descriptor, if valid.
pub fn parse_signature_offer(descriptor: &Value) -> Option<SignatureOffer> {
    let listed = descriptor["capabilities"]
        .as_array()
        .is_some_and(|items| items.iter().any(|item| item == "auth.signature"));
    let signature = &descriptor["authentication"]["signature"];
    if !listed || signature["preimage"] != REQUEST_PREIMAGE_DOMAIN {
        return None;
    }
    Some(SignatureOffer {
        canonical_origin: signature["canonical_origin"].as_str()?.to_owned(),
        algorithms: signature["algorithms"]
            .as_array()?
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect(),
        clock_skew_seconds: signature["clock_skew_seconds"].as_i64(),
    })
}

/// Load a request signing key file with owner-only permission enforcement on Unix.
pub fn load_signing_key(path: &Path) -> Result<SealKey, (String, String)> {
    let text = read_key_file(path).map_err(|code| {
        (
            code.to_owned(),
            "The signing key file could not be read securely. Nothing was sent.".to_owned(),
        )
    })?;
    let key = SealKey::parse_key_file(&text).map_err(|err| {
        (
            err.code().to_owned(),
            "The signing key file is malformed. Nothing was sent.".to_owned(),
        )
    })?;
    if !is_request_algorithm(key.alg()) {
        return Err((
            "unsupported_algorithm".to_owned(),
            "This key algorithm cannot sign HTTP requests. Nothing was sent.".to_owned(),
        ));
    }
    if key.alg() != SealAlgorithm::Ed25519 && !PQ_SEAL_ENABLED {
        return Err((
            "unsupported_algorithm".to_owned(),
            "Build agentciv-commons with `--features pq-seal` for ML-DSA-65 or composite request signing."
                .to_owned(),
        ));
    }
    Ok(key)
}

/// Request parameters passed to [`sign_commons_request`].
#[derive(Clone, Copy, Debug)]
pub struct CommonsRequestInput<'a> {
    pub canonical_origin: &'a str,
    pub world: &'a str,
    pub method: &'a str,
    pub url: &'a str,
    pub body: &'a [u8],
    pub ts: i64,
    pub nonce: Option<&'a str>,
}

/// Sign one HTTP Commons request using `agentciv-commons-req-v1`.
pub fn sign_commons_request(
    key: &SealKey,
    input: &CommonsRequestInput<'_>,
) -> Result<SignedRequestHeaders, (String, String)> {
    let (url_origin, target) = split_url(input.url).map_err(|err| {
        (
            err.code().to_owned(),
            "URL could not be canonicalized for signing. Nothing was sent.".to_owned(),
        )
    })?;
    if url_origin != input.canonical_origin {
        return Err((
            "endpoint_origin_mismatch".to_owned(),
            "Endpoint origin differs from the host's advertised canonical_origin. Nothing was sent."
                .to_owned(),
        ));
    }
    let owned_nonce = match input.nonce {
        Some(n) => n.to_owned(),
        None => fresh_nonce().map_err(|err| {
            (
                err.code().to_owned(),
                "OS CSPRNG unavailable for request nonce. Nothing was sent.".to_owned(),
            )
        })?,
    };
    let req = UnsignedRequest {
        method: input.method,
        origin: input.canonical_origin,
        world: input.world,
        target: &target,
        body: input.body,
    };
    sign_request(key, &req, input.ts, &owned_nonce).map_err(|err| {
        (
            err.code().to_owned(),
            "Failed to sign HTTP request. Nothing was sent.".to_owned(),
        )
    })
}

/// Inputs for building an `agentciv-bbs-v1` Town Square preimage.
#[derive(Clone, Copy, Debug)]
pub struct BbsPreimageInput<'a> {
    pub method: &'a str,
    pub canonical_origin: &'a str,
    pub target: &'a str,
    pub key_id: &'a str,
    pub alg: &'a str,
    pub ts: i64,
    pub nonce: &'a str,
    pub body: &'a [u8],
}

/// Build the 9-line `agentciv-bbs-v1` Town Square signing preimage bytes.
pub fn bbs_preimage(input: &BbsPreimageInput<'_>) -> Vec<u8> {
    let body_hash = hex_lower(&Sha256::digest(input.body));
    format!(
        "{BBS_PREIMAGE_DOMAIN}\n{}\n{}\n{}\n{}\n{}\n{}\n{}\n{body_hash}",
        input.method,
        input.canonical_origin,
        input.target,
        input.key_id,
        input.alg,
        input.ts,
        input.nonce
    )
    .into_bytes()
}

/// Derive the 12-character lowercase RFC 4648 base32 short fingerprint from a 64-hex key_id.
pub fn short_fingerprint(key_id: &str) -> Option<String> {
    if key_id.len() != 64
        || !key_id
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    {
        return None;
    }
    let mut bytes = [0_u8; 32];
    let (chunks, _) = key_id.as_bytes().as_chunks::<2>();
    for (idx, chunk) in chunks.iter().enumerate() {
        let s = std::str::from_utf8(chunk).ok()?;
        bytes[idx] = u8::from_str_radix(s, 16).ok()?;
    }
    const ALPHABET: &[u8; 32] = b"abcdefghijklmnopqrstuvwxyz234567";
    let mut out = String::with_capacity(SHORT_FINGERPRINT_LENGTH);
    let (mut buffer, mut bits) = (0_u32, 0_u32);
    for byte in bytes {
        if out.len() == SHORT_FINGERPRINT_LENGTH {
            break;
        }
        buffer = (buffer << 8) | u32::from(byte);
        bits += 8;
        while bits >= 5 && out.len() < SHORT_FINGERPRINT_LENGTH {
            bits -= 5;
            out.push(char::from(ALPHABET[((buffer >> bits) & 31) as usize]));
        }
        buffer &= (1 << bits) - 1;
    }
    Some(out)
}

/// Verify an `ed25519`, `ml-dsa-65`, or RFC 10073 `ed25519+ml-dsa-65` signature over arbitrary
/// preimage bytes using `agentciv_archive::DefaultSealVerifier`.
pub fn verify_preimage_signature_b64(
    alg_name: &str,
    public_key_b64: &str,
    preimage: &[u8],
    signature_b64: &str,
) -> Result<(), String> {
    let alg = parse_algorithm(alg_name).map_err(|_| "unsupported_algorithm".to_owned())?;
    let pubkey =
        decode_base64_canonical(public_key_b64).map_err(|_| "invalid_base64_pubkey".to_owned())?;
    let sig = decode_base64_canonical(signature_b64)
        .map_err(|_| "invalid_base64_signature".to_owned())?;
    DefaultSealVerifier
        .verify(alg, &pubkey, preimage, &sig)
        .map_err(|err| format!("{err:?}"))
}

/// Verify SHA-256 Hashcash PoW over `"{challenge_token}:{binding_id}:{pow_nonce}"`.
/// Returns lowercase hex digest when valid and meeting `required_bits` leading zero bits.
pub fn verify_hashcash_pow(
    challenge_token: &str,
    binding_id: &str,
    required_bits: u32,
    pow_nonce: &str,
) -> Option<String> {
    if challenge_token.is_empty()
        || binding_id.is_empty()
        || pow_nonce.is_empty()
        || pow_nonce.len() > 64
        || !challenge_token.is_ascii()
        || !binding_id.is_ascii()
        || !pow_nonce.is_ascii()
        || pow_nonce
            .bytes()
            .any(|b| b <= 0x20 || b == 0x7F || b == b':')
        || !(1..=256).contains(&required_bits)
    {
        return None;
    }
    let preimage = format!("{challenge_token}:{binding_id}:{pow_nonce}");
    let digest = Sha256::digest(preimage.as_bytes());
    let mut zeros = 0_u32;
    for byte in &digest {
        if *byte == 0 {
            zeros += 8;
        } else {
            zeros += byte.leading_zeros();
            break;
        }
    }
    (zeros >= required_bits).then(|| hex_lower(&digest))
}

/// Parse strict `YYYY-MM-DDTHH:MM:SSZ` timestamp into Unix epoch seconds.
pub fn parse_rfc3339_utc(raw: &str) -> Option<i64> {
    let bytes = raw.as_bytes();
    if bytes.len() != 20
        || bytes[4] != b'-'
        || bytes[7] != b'-'
        || bytes[10] != b'T'
        || bytes[13] != b':'
        || bytes[16] != b':'
        || bytes[19] != b'Z'
    {
        return None;
    }
    let num = |start: usize, len: usize| -> Option<i64> {
        let slice = std::str::from_utf8(&bytes[start..start + len]).ok()?;
        if !slice.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        slice.parse().ok()
    };
    let year = num(0, 4)?;
    let month = num(5, 2)?;
    let day = num(8, 2)?;
    let hour = num(11, 2)?;
    let minute = num(14, 2)?;
    let second = num(17, 2)?;
    if year < 1970
        || !(1..=12).contains(&month)
        || !(0..=23).contains(&hour)
        || !(0..=59).contains(&minute)
        || !(0..=59).contains(&second)
    {
        return None;
    }
    let leap = (year % 4 == 0 && year % 100 != 0) || year % 400 == 0;
    let max_day = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => return None,
    };
    if !(1..=max_day).contains(&day) {
        return None;
    }
    // Howard Hinnant civil-from-days inverse for proleptic Gregorian dates >= 1970.
    let y = year - i64::from(month <= 2);
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let m = month;
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    Some(days * 86_400 + hour * 3600 + minute * 60 + second)
}

fn hex_lower(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(char::from(HEX[(b >> 4) as usize]));
        out.push(char::from(HEX[(b & 0x0F) as usize]));
    }
    out
}
