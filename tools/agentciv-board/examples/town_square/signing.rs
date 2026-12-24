//! Standard Town Square request format. Never sign an arbitrary caller-supplied URL.
use super::*;
use agentciv_archive::{issue::MlDsaRandomness, seal::encode_base64};
use sha2::{Digest, Sha256};

pub(super) fn headers(
    key: &SealKey,
    method: Method,
    origin: &str,
    path: &str,
    body: &[u8],
) -> Result<SignedRequestHeaders> {
    let verb = match (method, path) {
        (Method::Post, "/v1/keys" | "/v1/posts") => "POST",
        (Method::Delete, p)
            if body.is_empty()
                && p.strip_prefix("/v1/posts/")
                    .is_some_and(|id| post_id(id).is_ok()) =>
        {
            "DELETE"
        }
        _ => return Err("invalid_target"),
    };
    if !local(origin) {
        return Err("loopback_only");
    }
    let mut headers = SignedRequestHeaders {
        key_id: key.key_id().to_string(),
        alg: key.alg().as_str().to_string(),
        ts: time::now().to_string(),
        nonce: fresh_nonce().map_err(|_| "randomness_unavailable")?,
        signature_b64: String::new(),
    };
    let message = [
        "agentciv-bbs-v1",
        verb,
        origin,
        path,
        &headers.key_id,
        &headers.alg,
        &headers.ts,
        &headers.nonce,
        &body_sha256_hex(body),
    ]
    .join("\n");
    let signature = key
        .sign(message.as_bytes(), MlDsaRandomness::Hedged)
        .map_err(|_| "signing_failed")?;
    headers.signature_b64 = encode_base64(&signature);
    Ok(headers)
}

// Pay the advertised local admission cost once per explicit confirmation.
// Bound the token, work factor and total attempts independently.
pub(super) fn proof(doc: &Value, binding: &str) -> Result<String> {
    let token = doc["challenge_token"]
        .as_str()
        .filter(|v| {
            (1..=1024).contains(&v.len()) && v.bytes().all(|b| b.is_ascii_graphic() && b != b':')
        })
        .ok_or("invalid_challenge")?;
    let bits = doc["difficulty_bits"]
        .as_u64()
        .filter(|n| (1..=22).contains(n))
        .ok_or("unsupported_cost")?;
    let prefix = Sha256::new().chain_update(format!("{token}:{binding}:"));
    for n in 0..(1_u64 << (bits + 4)) {
        let nonce = n.to_string();
        let bytes = prefix.clone().chain_update(nonce.as_bytes()).finalize();
        let first = u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
        if u64::from(first.leading_zeros()) >= bits {
            return Ok(nonce);
        }
    }
    Err("work_limit")
}
