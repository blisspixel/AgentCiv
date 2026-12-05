//! `sign-request KEYFILE --method METHOD --url URL --world WORLD [--body FILE]
//! [--origin ORIGIN] [--ts SECONDS] [--nonce HEX]`: sign one HTTP Commons request
//! (`docs/SIGNED_REQUESTS.md`) with a local key file and print the five signature headers.
//!
//! It never contacts a network and never prints the private key. The caller sends the request
//! with exactly the method, target, and body bytes that were signed, plus the printed headers,
//! and with no `Authorization` header.

use agentciv_archive::issue::SealKey;
use agentciv_archive::issue::files::read_key_file;
use agentciv_archive::request_signing::{
    UnsignedRequest, body_sha256_hex, fresh_nonce, is_request_algorithm, sign_request, split_url,
};
use agentciv_archive::{MAX_INPUT_BYTES, Result};
use serde_json::{Map, Value, json};
use std::fs::File;
use std::io::Read;
use std::path::Path;

#[derive(Default)]
struct Arguments<'a> {
    key: Option<&'a str>,
    method: Option<&'a str>,
    url: Option<&'a str>,
    world: Option<&'a str>,
    body: Option<&'a str>,
    origin: Option<&'a str>,
    ts: Option<&'a str>,
    nonce: Option<&'a str>,
}

fn parse_arguments(args: &[String]) -> Result<Arguments<'_>> {
    let mut parsed = Arguments::default();
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        let slot = match arg.as_str() {
            "--method" => &mut parsed.method,
            "--url" => &mut parsed.url,
            "--world" => &mut parsed.world,
            "--body" => &mut parsed.body,
            "--origin" => &mut parsed.origin,
            "--ts" => &mut parsed.ts,
            "--nonce" => &mut parsed.nonce,
            flag if flag.starts_with("--") => return Err(super::USAGE),
            path => {
                if parsed.key.replace(path).is_some() {
                    return Err(super::USAGE);
                }
                continue;
            }
        };
        let value = rest.next().ok_or(super::USAGE)?;
        if slot.replace(value.as_str()).is_some() {
            return Err(super::USAGE);
        }
    }
    Ok(parsed)
}

/// `X-AgentCiv-Ts` grammar: base 10, no sign, no leading zero except `0`, at most 12 digits.
fn parse_ts(text: &str) -> Result<i64> {
    let valid = !text.is_empty()
        && text.len() <= 12
        && text.bytes().all(|byte| byte.is_ascii_digit())
        && (text == "0" || !text.starts_with('0'));
    if !valid {
        return Err("invalid_timestamp");
    }
    text.parse().map_err(|_| "invalid_timestamp")
}

fn read_body(path: &str) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    File::open(path)
        .map_err(|_| "body_unreadable")?
        .take((MAX_INPUT_BYTES + 1) as u64)
        .read_to_end(&mut bytes)
        .map_err(|_| "body_unreadable")?;
    if bytes.len() > MAX_INPUT_BYTES {
        return Err("body_too_large");
    }
    Ok(bytes)
}

/// Run `sign-request`. Every failure returns `Err` with one code and prints no headers.
pub fn run(args: &[String]) -> Result<(Value, bool)> {
    let parsed = parse_arguments(args)?;
    let (Some(key_path), Some(method), Some(url), Some(world)) =
        (parsed.key, parsed.method, parsed.url, parsed.world)
    else {
        return Err(super::USAGE);
    };
    let (url_origin, target) = split_url(url).map_err(|error| error.code())?;
    let origin = parsed.origin.unwrap_or(&url_origin);
    let key_text = read_key_file(Path::new(key_path))?;
    let key = SealKey::parse_key_file(&key_text).map_err(|error| error.code())?;
    if !is_request_algorithm(key.alg()) {
        return Err("unsupported_algorithm");
    }
    let body = parsed.body.map(read_body).transpose()?.unwrap_or_default();
    let ts = match parsed.ts {
        Some(text) => parse_ts(text)?,
        None => super::now_seconds()?,
    };
    let nonce = match parsed.nonce {
        Some(text) => text.to_owned(),
        None => fresh_nonce().map_err(|error| error.code())?,
    };
    let request = UnsignedRequest {
        method,
        origin,
        world,
        target: &target,
        body: &body,
    };
    let headers = sign_request(&key, &request, ts, &nonce).map_err(|error| error.code())?;
    let mut header_map = Map::new();
    for (name, value) in headers.pairs() {
        header_map.insert(name.to_owned(), json!(value));
    }
    Ok((
        json!({
            "signed": true,
            "preimage": agentciv_archive::request_signing::REQUEST_PREIMAGE_DOMAIN,
            "alg": headers.alg,
            "key_id": headers.key_id,
            "method": method,
            "origin": origin,
            "world": world,
            "target": target,
            "body_bytes": body.len(),
            "body_sha256": body_sha256_hex(&body),
            "headers": header_map,
            "send_authorization_header": false,
            "private_key_printed": false
        }),
        true,
    ))
}
