//! Structural checks for the signed-request vectors in
//! `conformance/vectors/signed-request-vectors.json`.
//!
//! This tool has no signature library, so it does not verify Ed25519,
//! ML-DSA-65, or `ed25519+ml-dsa-65` composite signature bytes. It recomputes
//! every key identifier, body digest,
//! and preimage, checks the descriptor example against the world schema, and
//! predicts each expected outcome from header syntax, registration, clock, and
//! nonce state plus byte equality between what the signer signed and what the
//! host received. Signature validity and generator byte equality are checked by
//! `conformance/vectors/test_signed_request_vectors.py` with the `cryptography`
//! version pinned in `requirements-dev.txt`.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::{CheckResult, read_json, schema_registry, validate_with_registry};

const VECTORS: &str = "conformance/vectors/signed-request-vectors.json";
const FORMAT: &str = "agentciv-signed-request-vectors/0.1";
const DOMAIN: &str = "agentciv-commons-req-v1";
const HEADERS: [&str; 5] = [
    "X-AgentCiv-Key-Id",
    "X-AgentCiv-Alg",
    "X-AgentCiv-Ts",
    "X-AgentCiv-Nonce",
    "X-AgentCiv-Sig",
];

/// RFC 10073 label for `id-MLDSA65-Ed25519-SHA512`, also the ML-DSA-65 component's context.
const COMPOSITE_LABEL: &str = "COMPSIG-MLDSA65-Ed25519-SHA512";

fn signature_length(alg: &str) -> Option<usize> {
    match alg {
        "ed25519" => Some(64),
        "ml-dsa-65" => Some(3309),
        "ed25519+ml-dsa-65" => Some(3309 + 64),
        _ => None,
    }
}

fn public_key_length(alg: &str) -> Option<usize> {
    match alg {
        "ed25519" => Some(32),
        "ml-dsa-65" => Some(1952),
        "ed25519+ml-dsa-65" => Some(1952 + 32),
        _ => None,
    }
}

/// Hex length of a test key's private seed: a composite key is the 32-byte
/// ML-DSA-65 seed followed by the 32-byte Ed25519 secret.
fn seed_hex_length(alg: &str) -> usize {
    if alg == "ed25519+ml-dsa-65" { 128 } else { 64 }
}

fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// The shipped key identifier: lowercase hex SHA-256(alg ":" public key).
pub(crate) fn key_id(alg: &str, public_key: &[u8]) -> String {
    let mut input = Vec::with_capacity(alg.len() + 1 + public_key.len());
    input.extend_from_slice(alg.as_bytes());
    input.push(b':');
    input.extend_from_slice(public_key);
    sha256_hex(&input)
}

const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

fn b64_encode(bytes: &[u8]) -> String {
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

/// Decode standard padded base64 and accept it only when re-encoding gives the same text.
pub(crate) fn canonical_b64decode(text: &str) -> Option<Vec<u8>> {
    if text.is_empty() || !text.len().is_multiple_of(4) {
        return None;
    }
    let mut bits = Vec::with_capacity(text.len());
    let padding = text.bytes().rev().take_while(|byte| *byte == b'=').count();
    if padding > 2 {
        return None;
    }
    for byte in text.bytes().take(text.len() - padding) {
        let value = ALPHABET.iter().position(|candidate| *candidate == byte)?;
        bits.push(value as u32);
    }
    let mut out = Vec::with_capacity(text.len() / 4 * 3);
    for chunk in bits.chunks(4) {
        let mut n = 0u32;
        for (index, value) in chunk.iter().enumerate() {
            n |= value << (18 - 6 * index);
        }
        let bytes = [(n >> 16) as u8, (n >> 8) as u8, n as u8];
        out.extend_from_slice(&bytes[..chunk.len() - 1]);
    }
    (b64_encode(&out) == text).then_some(out)
}

pub(crate) fn preimage(fields: [&str; 9]) -> Option<String> {
    if fields.iter().any(|field| field.contains(['\n', '\r'])) {
        return None;
    }
    let mut lines = vec![DOMAIN];
    lines.extend(fields);
    Some(lines.join("\n"))
}

fn is_lower_hex(text: &str, len: usize) -> bool {
    text.len() == len
        && text
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

fn is_timestamp(text: &str) -> bool {
    text == "0"
        || (!text.is_empty()
            && text.len() <= 12
            && !text.starts_with('0')
            && text.bytes().all(|byte| byte.is_ascii_digit()))
}

fn text<'a>(value: &'a Value, key: &str, at: &str, issues: &mut Vec<String>) -> &'a str {
    match value.get(key).and_then(Value::as_str) {
        Some(found) => found,
        None => {
            issues.push(format!("{at}: missing string field {key}"));
            ""
        }
    }
}

fn integer(value: &Value, key: &str, at: &str, issues: &mut Vec<String>) -> i64 {
    match value.get(key).and_then(Value::as_i64) {
        Some(found) => found,
        None => {
            issues.push(format!("{at}: missing integer field {key}"));
            0
        }
    }
}

fn array<'a>(value: &'a Value, key: &str, at: &str, issues: &mut Vec<String>) -> &'a [Value] {
    match value.get(key).and_then(Value::as_array) {
        Some(found) => found,
        None => {
            issues.push(format!("{at}: missing array field {key}"));
            &[]
        }
    }
}

struct Host {
    world: String,
    origin: String,
    algorithms: BTreeSet<String>,
    now: i64,
    skew: i64,
    seen: BTreeSet<(String, String)>,
}

struct KeyRecord {
    alg: String,
    key_id: String,
    registered: bool,
    principal: Option<String>,
}

#[derive(Debug, PartialEq)]
struct Predicted {
    status: Option<i64>,
    code: Option<&'static str>,
    reason: Option<&'static str>,
}

impl Predicted {
    fn fail(status: i64, code: &'static str, reason: &'static str) -> Self {
        Self {
            status: Some(status),
            code: Some(code),
            reason: Some(reason),
        }
    }
}

/// Check the committed vectors file. Returns issues; an unreadable file is an error.
pub fn check_signed_request_vectors(root: &Path) -> CheckResult<Vec<String>> {
    let document = read_json(&root.join(VECTORS))?;
    let world_path = root.join("schemas/world.schema.json");
    let world_schema = read_json(&world_path)?;
    let registry = schema_registry(&[world_path])?;
    let mut issues = Vec::new();
    let descriptor = document.get("descriptor_example").unwrap_or(&Value::Null);
    if let Err(error) = validate_with_registry(&world_schema, descriptor, &registry) {
        issues.push(format!("descriptor_example: {error}"));
    }
    issues.extend(check_document(&document));
    let mut issues: Vec<String> = issues
        .into_iter()
        .map(|issue| format!("{VECTORS}: {issue}"))
        .collect();
    issues.extend(check_problem_fixtures(root)?);
    Ok(issues)
}

const PROBLEM_FIXTURES: &str = "conformance/fixtures/signed-requests";
/// The two `400` codes the extension adds, each with one example problem body.
const PROBLEM_CODES: [&str; 2] = ["ambiguous_credentials", "invalid_signature_headers"];

/// Validate the example problem bodies against the problem schema. Each new code
/// needs exactly one fixture, named after it, with status 400 and a matching type.
fn check_problem_fixtures(root: &Path) -> CheckResult<Vec<String>> {
    let schema_path = root.join("schemas/problem.schema.json");
    let schema = read_json(&schema_path)?;
    let registry = schema_registry(&[schema_path])?;
    let mut issues = Vec::new();
    let mut seen = BTreeSet::new();
    let mut entries = std::fs::read_dir(root.join(PROBLEM_FIXTURES))?
        .map(|entry| entry.map(|entry| entry.path()))
        .collect::<Result<Vec<_>, _>>()?;
    entries.sort();
    for path in entries {
        let name = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        let at = format!("{PROBLEM_FIXTURES}/{name}");
        let Some(code) = name
            .strip_prefix("problem-")
            .and_then(|rest| rest.strip_suffix(".json"))
            .map(|stem| stem.replace('-', "_"))
            .filter(|code| PROBLEM_CODES.contains(&code.as_str()))
        else {
            issues.push(format!(
                "{at}: not a problem fixture for a signed-request code"
            ));
            continue;
        };
        let problem = read_json(&path)?;
        if let Err(error) = validate_with_registry(&schema, &problem, &registry) {
            issues.push(format!("{at}: {error}"));
        }
        if problem["code"] != code.as_str()
            || problem["status"] != 400
            || problem["type"] != format!("https://agentciv.io/problems/{code}").as_str()
        {
            issues.push(format!("{at}: code, status, or type does not match {code}"));
        }
        seen.insert(code);
    }
    for code in PROBLEM_CODES {
        if !seen.contains(code) {
            issues.push(format!(
                "{PROBLEM_FIXTURES}: missing problem fixture for {code}"
            ));
        }
    }
    Ok(issues)
}

fn check_document(document: &Value) -> Vec<String> {
    let mut issues = Vec::new();
    if document.get("format").and_then(Value::as_str) != Some(FORMAT) {
        issues.push(format!("format must be {FORMAT}"));
    }
    let empty = text(document, "empty_body_sha256", "document", &mut issues);
    if empty != sha256_hex(b"") {
        issues.push("empty_body_sha256 is not the SHA-256 of zero bytes".to_owned());
    }
    let host_value = document.get("host").unwrap_or(&Value::Null);
    let host = Host {
        world: text(host_value, "world", "host", &mut issues).to_owned(),
        origin: text(host_value, "canonical_origin", "host", &mut issues).to_owned(),
        algorithms: array(host_value, "algorithms", "host", &mut issues)
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect(),
        now: integer(host_value, "now_unix", "host", &mut issues),
        skew: integer(host_value, "clock_skew_seconds", "host", &mut issues),
        seen: array(host_value, "seen_nonces", "host", &mut issues)
            .iter()
            .map(|item| {
                (
                    text(item, "key_id", "host.seen_nonces", &mut issues).to_owned(),
                    text(item, "nonce", "host.seen_nonces", &mut issues).to_owned(),
                )
            })
            .collect(),
    };
    let ttl = integer(host_value, "nonce_ttl_seconds", "host", &mut issues);
    if ttl < host.skew {
        issues.push("host: nonce_ttl_seconds is shorter than clock_skew_seconds".to_owned());
    }
    check_descriptor(document, &host, ttl, &mut issues);
    let keys = check_keys(document, &mut issues);
    check_cases(document, &host, &keys, &mut issues);
    issues
}

fn check_descriptor(document: &Value, host: &Host, ttl: i64, issues: &mut Vec<String>) {
    let descriptor = document.get("descriptor_example").unwrap_or(&Value::Null);
    let capabilities = array(descriptor, "capabilities", "descriptor_example", issues);
    if !capabilities.iter().any(|item| item == "auth.signature") {
        issues.push("descriptor_example: auth.signature capability is missing".to_owned());
    }
    if descriptor.get("id").and_then(Value::as_str) != Some(host.world.as_str()) {
        issues.push("descriptor_example: id differs from host.world".to_owned());
    }
    let signature = &descriptor["authentication"]["signature"];
    let at = "descriptor_example.authentication.signature";
    if text(signature, "preimage", at, issues) != DOMAIN {
        issues.push(format!("{at}: preimage must be {DOMAIN}"));
    }
    if text(signature, "canonical_origin", at, issues) != host.origin {
        issues.push(format!("{at}: canonical_origin differs from host"));
    }
    let algorithms: BTreeSet<String> = array(signature, "algorithms", at, issues)
        .iter()
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect();
    if algorithms != host.algorithms {
        issues.push(format!("{at}: algorithms differ from host"));
    }
    if integer(signature, "clock_skew_seconds", at, issues) != host.skew
        || integer(signature, "nonce_ttl_seconds", at, issues) != ttl
    {
        issues.push(format!("{at}: clock or nonce window differs from host"));
    }
    if let Some(endpoints) = descriptor.get("endpoints").and_then(Value::as_object) {
        for (name, url) in endpoints {
            let url = url.as_str().unwrap_or_default();
            let origin_matches = url
                .strip_prefix(host.origin.as_str())
                .is_some_and(|rest| rest.starts_with('/'));
            if !origin_matches {
                issues.push(format!(
                    "descriptor_example.endpoints.{name}: not on the canonical origin"
                ));
            }
        }
    }
}

fn check_keys(document: &Value, issues: &mut Vec<String>) -> BTreeMap<String, KeyRecord> {
    let mut keys = BTreeMap::new();
    let mut ids = BTreeSet::new();
    for key in array(document, "keys", "document", issues) {
        let name = text(key, "name", "keys[]", issues).to_owned();
        let at = format!("keys.{name}");
        let alg = text(key, "alg", &at, issues).to_owned();
        let seed_len = seed_hex_length(&alg);
        if !is_lower_hex(text(key, "seed_hex", &at, issues), seed_len) {
            issues.push(format!(
                "{at}: seed_hex must be {seed_len} lowercase hex characters"
            ));
        }
        let public_key = canonical_b64decode(text(key, "public_key_b64", &at, issues));
        let Some(public_key) = public_key else {
            issues.push(format!("{at}: public_key_b64 is not canonical base64"));
            continue;
        };
        if public_key_length(&alg) != Some(public_key.len()) {
            issues.push(format!("{at}: public key length does not fit {alg}"));
        }
        if text(key, "public_key_sha256", &at, issues) != sha256_hex(&public_key) {
            issues.push(format!("{at}: public_key_sha256 mismatch"));
        }
        let derived = key_id(&alg, &public_key);
        if text(key, "key_id", &at, issues) != derived {
            issues.push(format!(
                "{at}: key_id is not hex(SHA-256(alg \":\" public key))"
            ));
        }
        if !ids.insert(derived.clone()) {
            issues.push(format!("{at}: duplicate key_id"));
        }
        let registered = key.get("registered").and_then(Value::as_bool) == Some(true);
        let principal = key
            .get("principal")
            .and_then(Value::as_str)
            .map(str::to_owned);
        if registered && principal.is_none() {
            issues.push(format!("{at}: a registered key needs one principal"));
        }
        let record = KeyRecord {
            alg,
            key_id: derived,
            registered,
            principal,
        };
        if keys.insert(name, record).is_some() {
            issues.push(format!("{at}: duplicate key name"));
        }
    }
    keys
}

fn header_values<'a>(headers: &'a [Value], name: &str) -> Vec<&'a str> {
    headers
        .iter()
        .filter_map(Value::as_array)
        .filter(|pair| {
            pair.first()
                .and_then(Value::as_str)
                .is_some_and(|header| header.eq_ignore_ascii_case(name))
        })
        .filter_map(|pair| pair.get(1).and_then(Value::as_str))
        .map(|value| value.trim_matches([' ', '\t']))
        .collect()
}

fn check_cases(
    document: &Value,
    host: &Host,
    keys: &BTreeMap<String, KeyRecord>,
    issues: &mut Vec<String>,
) {
    let registered: BTreeMap<&str, &KeyRecord> = keys
        .values()
        .filter(|key| key.registered)
        .map(|key| (key.key_id.as_str(), key))
        .collect();
    let mut ids = BTreeSet::new();
    let cases = array(document, "cases", "document", issues);
    if cases.is_empty() {
        issues.push("no cases".to_owned());
    }
    let (mut valid, mut invalid) = (0, 0);
    for case in cases {
        let id = text(case, "id", "cases[]", issues).to_owned();
        let at = format!("cases.{id}");
        if !ids.insert(id.clone()) {
            issues.push(format!("{at}: duplicate case id"));
        }
        let signer = case.get("signer").unwrap_or(&Value::Null);
        let Some(key) = keys.get(text(signer, "key", &at, issues)) else {
            issues.push(format!("{at}: signer key is not listed"));
            continue;
        };
        let signed = check_signer(signer, key, host, &at, issues);
        check_construction(case, key, &at, issues);
        let predicted = predict(case, host, &registered, signed.as_deref(), &at, issues);
        let expected = case.get("expected").unwrap_or(&Value::Null);
        let expected_valid = expected.get("valid").and_then(Value::as_bool);
        let principal = expected.get("principal").and_then(Value::as_str);
        match predicted {
            Ok(principal_found) => {
                valid += 1;
                if expected_valid != Some(true) || principal != Some(principal_found.as_str()) {
                    issues.push(format!(
                        "{at}: structure predicts acceptance as {principal_found}"
                    ));
                }
            }
            Err(predicted) => {
                invalid += 1;
                let actual = Predicted {
                    status: expected.get("status").and_then(Value::as_i64),
                    code: expected
                        .get("code")
                        .and_then(Value::as_str)
                        .and_then(static_code),
                    reason: expected
                        .get("reason")
                        .and_then(Value::as_str)
                        .and_then(static_reason),
                };
                if expected_valid != Some(false) || actual != predicted {
                    issues.push(format!("{at}: structure predicts {predicted:?}"));
                }
            }
        }
    }
    if valid == 0 || invalid == 0 {
        issues.push("cases need both accepted and rejected requests".to_owned());
    }
}

fn static_code(code: &str) -> Option<&'static str> {
    [
        "authentication_required",
        "invalid_signature_headers",
        "ambiguous_credentials",
    ]
    .into_iter()
    .find(|known| *known == code)
}

fn static_reason(reason: &str) -> Option<&'static str> {
    [
        "unsigned",
        "both_schemes",
        "missing_or_repeated",
        "malformed_value",
        "malformed_signature",
        "unknown_key",
        "alg_mismatch",
        "timestamp_skew",
        "signature_invalid",
        "nonce_replayed",
    ]
    .into_iter()
    .find(|known| *known == reason)
}

/// A constructed composite negative must name a composite signer and a
/// construction that differs from the standard one: the RFC 10073 label, the
/// label as the ML-DSA-65 context, and an empty application context. The
/// Python check verifies the sent signature under that construction.
fn check_construction(case: &Value, key: &KeyRecord, at: &str, issues: &mut Vec<String>) {
    let Some(construction) = case.get("sent_signature_construction") else {
        return;
    };
    let at = format!("{at}.sent_signature_construction");
    let label = text(construction, "label_utf8", &at, issues);
    let context = text(construction, "ml_dsa_context_hex", &at, issues);
    let application = text(construction, "application_context_hex", &at, issues);
    let hex_label: String = COMPOSITE_LABEL
        .bytes()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    let hex_ok = |value: &str| value.len().is_multiple_of(2) && is_lower_hex(value, value.len());
    if !hex_ok(context) || !hex_ok(application) || application.len() > 510 {
        issues.push(format!(
            "{at}: contexts must be lowercase hex of at most 255 bytes"
        ));
    }
    if key.alg != "ed25519+ml-dsa-65"
        || (label == COMPOSITE_LABEL && context == hex_label && application.is_empty())
    {
        issues.push(format!(
            "{at}: must describe a non-standard composite construction"
        ));
    }
}

/// Rebuild what the signer signed and check its digests. Returns the signed preimage.
fn check_signer(
    signer: &Value,
    key: &KeyRecord,
    host: &Host,
    at: &str,
    issues: &mut Vec<String>,
) -> Option<String> {
    let body = text(signer, "body_utf8", at, issues);
    let body_hash = sha256_hex(body.as_bytes());
    if text(signer, "raw_body_sha256", at, issues) != body_hash {
        issues.push(format!("{at}: signer raw_body_sha256 mismatch"));
    }
    let signature = canonical_b64decode(text(signer, "signature_b64", at, issues));
    if signature.map(|bytes| bytes.len()) != signature_length(&key.alg) {
        issues.push(format!(
            "{at}: signer signature is not canonical base64 of a {} signature",
            key.alg
        ));
    }
    let rebuilt = preimage([
        text(signer, "method", at, issues),
        &host.origin,
        text(signer, "world", at, issues),
        text(signer, "target", at, issues),
        text(signer, "key_id", at, issues),
        text(signer, "alg", at, issues),
        text(signer, "ts", at, issues),
        text(signer, "nonce", at, issues),
        &body_hash,
    ]);
    let stored = text(signer, "signed_preimage_utf8", at, issues);
    if rebuilt.as_deref() != Some(stored) {
        issues.push(format!(
            "{at}: signed_preimage_utf8 does not match the signer fields"
        ));
    }
    if text(signer, "signed_preimage_sha256", at, issues) != sha256_hex(stored.as_bytes()) {
        issues.push(format!("{at}: signed_preimage_sha256 mismatch"));
    }
    rebuilt
}

/// Predict the host outcome. `Ok(principal)` means acceptance.
fn predict(
    case: &Value,
    host: &Host,
    registered: &BTreeMap<&str, &KeyRecord>,
    signed: Option<&str>,
    at: &str,
    issues: &mut Vec<String>,
) -> Result<String, Predicted> {
    let request = case.get("request").unwrap_or(&Value::Null);
    let headers = array(request, "headers", at, issues);
    let host_preimage = case.get("host_preimage_utf8");
    let present: Vec<Vec<&str>> = HEADERS
        .iter()
        .map(|name| header_values(headers, name))
        .collect();
    let syntax = syntax_failure(headers, &present);
    if let Some(failure) = syntax {
        if host_preimage != Some(&Value::Null) {
            issues.push(format!("{at}: host_preimage_utf8 must be null for a 400"));
        }
        return Err(failure);
    }
    let [key_id, alg, ts, nonce, sig] = [0, 1, 2, 3, 4].map(|index| present[index][0]);
    let body = text(request, "body_utf8", at, issues);
    let rebuilt = preimage([
        text(request, "method", at, issues),
        &host.origin,
        &host.world,
        text(request, "target", at, issues),
        key_id,
        alg,
        ts,
        nonce,
        &sha256_hex(body.as_bytes()),
    ]);
    let stored = host_preimage.and_then(Value::as_str);
    if rebuilt.as_deref() != stored {
        issues.push(format!(
            "{at}: host_preimage_utf8 does not match the request"
        ));
    }
    if case.get("host_preimage_sha256").and_then(Value::as_str)
        != stored.map(|text| sha256_hex(text.as_bytes())).as_deref()
    {
        issues.push(format!("{at}: host_preimage_sha256 mismatch"));
    }
    let Some(key) = registered.get(key_id) else {
        return Err(Predicted::fail(
            401,
            "authentication_required",
            "unknown_key",
        ));
    };
    if !host.algorithms.contains(alg) || key.alg != alg {
        return Err(Predicted::fail(
            401,
            "authentication_required",
            "alg_mismatch",
        ));
    }
    let skewed = ts
        .parse::<i64>()
        .map_or(true, |ts| (host.now - ts).abs() > host.skew);
    if skewed {
        return Err(Predicted::fail(
            401,
            "authentication_required",
            "timestamp_skew",
        ));
    }
    let signer_sig = case["signer"]["signature_b64"].as_str();
    let signer_key = case["signer"]["key_id"].as_str();
    let signer_alg = case["signer"]["alg"].as_str();
    // The stored signer signature is verified by the Python check. Here, a request
    // is predicted to verify only when it carries those exact bytes over the exact
    // preimage the signer signed, with the signer's own key id and algorithm.
    let same = signed.is_some()
        && signed == rebuilt.as_deref()
        && signer_sig == Some(sig)
        && signer_key == Some(key_id)
        && signer_alg == Some(alg)
        && key.key_id == key_id;
    if !same {
        return Err(Predicted::fail(
            401,
            "authentication_required",
            "signature_invalid",
        ));
    }
    if host.seen.contains(&(key_id.to_owned(), nonce.to_owned())) {
        return Err(Predicted::fail(
            401,
            "authentication_required",
            "nonce_replayed",
        ));
    }
    Ok(key.principal.clone().unwrap_or_default())
}

fn syntax_failure(headers: &[Value], present: &[Vec<&str>]) -> Option<Predicted> {
    if present.iter().all(Vec::is_empty) {
        return Some(Predicted::fail(401, "authentication_required", "unsigned"));
    }
    if !header_values(headers, "Authorization").is_empty() {
        return Some(Predicted::fail(
            400,
            "ambiguous_credentials",
            "both_schemes",
        ));
    }
    if present.iter().any(|values| values.len() != 1) {
        return Some(Predicted::fail(
            400,
            "invalid_signature_headers",
            "missing_or_repeated",
        ));
    }
    let [key_id, alg, ts, nonce, sig] = [0, 1, 2, 3, 4].map(|index| present[index][0]);
    let Some(length) = signature_length(alg) else {
        return Some(Predicted::fail(
            400,
            "invalid_signature_headers",
            "malformed_value",
        ));
    };
    if !is_lower_hex(key_id, 64) || !is_timestamp(ts) || !is_lower_hex(nonce, 32) {
        return Some(Predicted::fail(
            400,
            "invalid_signature_headers",
            "malformed_value",
        ));
    }
    if canonical_b64decode(sig).map(|bytes| bytes.len()) != Some(length) {
        return Some(Predicted::fail(
            400,
            "invalid_signature_headers",
            "malformed_signature",
        ));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn root() -> std::path::PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
    }

    fn committed() -> Value {
        read_json(&root().join(VECTORS)).unwrap()
    }

    fn case_mut<'a>(document: &'a mut Value, id: &str) -> &'a mut Value {
        document["cases"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|case| case["id"] == id)
            .unwrap()
    }

    #[test]
    fn committed_vectors_pass() {
        let issues = check_signed_request_vectors(&root()).unwrap();
        assert!(issues.is_empty(), "{issues:#?}");
    }

    #[test]
    fn rfc8032_test_key_id_matches_the_shipped_formula() {
        let public_key =
            canonical_b64decode("11qYAYKxCrfVS/7TyWQHOg7hcvPapiMlrwIaaPcHURo=").unwrap();
        assert_eq!(public_key.len(), 32);
        let document = committed();
        assert_eq!(
            document["keys"][0]["key_id"],
            key_id("ed25519", &public_key)
        );
    }

    #[test]
    fn base64_is_canonical_only() {
        assert_eq!(canonical_b64decode("Zm9v").unwrap(), b"foo");
        assert_eq!(canonical_b64decode("Zm8=").unwrap(), b"fo");
        assert_eq!(canonical_b64decode("Zg==").unwrap(), b"f");
        for bad in ["", "Zg", "Zh==", "Zg=", "Z===", "Zm9-", "Zm9v\n", "Zg=a"] {
            assert!(canonical_b64decode(bad).is_none(), "{bad}");
        }
        assert_eq!(b64_encode(b"foob"), "Zm9vYg==");
    }

    #[test]
    fn preimage_refuses_line_breaks() {
        let line = "x";
        assert!(preimage([line, line, "civ:a\nb", line, line, line, line, line, line]).is_none());
        assert!(preimage([line, line, line, line, line, line, "1\r", line, line]).is_none());
        assert_eq!(preimage([line; 9]).unwrap().split('\n').count(), 10);
    }

    #[test]
    fn composite_cases_are_predicted_and_constructions_are_checked() {
        let document = committed();
        let hybrid = document["keys"]
            .as_array()
            .unwrap()
            .iter()
            .find(|key| key["alg"] == "ed25519+ml-dsa-65")
            .unwrap();
        assert_eq!(hybrid["seed_hex"].as_str().unwrap().len(), 128);
        assert_eq!(signature_length("ed25519+ml-dsa-65"), Some(3373));
        assert_eq!(public_key_length("ed25519+ml-dsa-65"), Some(1984));
        assert!(check_document(&document).is_empty());

        let id = "ed25519+ml-dsa-65.submit.wrong_label";
        let mut standard = committed();
        case_mut(&mut standard, id)["sent_signature_construction"] = serde_json::json!({
            "label_utf8": COMPOSITE_LABEL,
            "ml_dsa_context_hex": COMPOSITE_LABEL.bytes().map(|b| format!("{b:02x}")).collect::<String>(),
            "application_context_hex": ""
        });
        assert!(
            check_document(&standard)
                .iter()
                .any(|issue| issue.contains("non-standard composite construction"))
        );
        let mut malformed = committed();
        case_mut(&mut malformed, id)["sent_signature_construction"]["application_context_hex"] =
            Value::from("ABC");
        assert!(
            check_document(&malformed)
                .iter()
                .any(|issue| issue.contains("lowercase hex"))
        );
        let mut wrong_key = committed();
        case_mut(&mut wrong_key, "ed25519.submit.valid")["sent_signature_construction"] =
            case_mut(&mut committed(), id)["sent_signature_construction"].clone();
        assert!(
            check_document(&wrong_key)
                .iter()
                .any(|issue| issue.contains("non-standard composite construction"))
        );
        let mut short_seed = committed();
        for key in short_seed["keys"].as_array_mut().unwrap() {
            if key["alg"] == "ed25519+ml-dsa-65" {
                key["seed_hex"] = Value::from("00".repeat(32));
            }
        }
        assert!(
            check_document(&short_seed)
                .iter()
                .any(|issue| issue.contains("seed_hex must be 128"))
        );
    }

    #[test]
    fn timestamp_syntax() {
        for good in ["0", "1", "1795910400", "999999999999"] {
            assert!(is_timestamp(good), "{good}");
        }
        for bad in ["", "01", "+1", "-1", "1.0", "1000000000000", " 1"] {
            assert!(!is_timestamp(bad), "{bad}");
        }
    }

    #[test]
    fn tampered_documents_are_reported() {
        let mut document = committed();
        case_mut(&mut document, "ed25519.submit.stale_timestamp")["expected"] =
            serde_json::json!({"valid": true, "principal": "agent:abc123"});
        assert!(
            check_document(&document)
                .iter()
                .any(|issue| issue.contains("stale_timestamp") && issue.contains("predicts"))
        );

        let mut document = committed();
        case_mut(&mut document, "ed25519.submit.valid")["request"]["body_utf8"] = Value::from("{}");
        let issues = check_document(&document);
        assert!(
            issues
                .iter()
                .any(|issue| issue.contains("host_preimage_utf8 does not match"))
        );
        assert!(issues.iter().any(|issue| issue.contains("predicts")));

        let mut document = committed();
        case_mut(&mut document, "ml-dsa-65.submit.valid")["signer"]["raw_body_sha256"] =
            Value::from("00");
        assert!(
            check_document(&document)
                .iter()
                .any(|issue| issue.contains("raw_body_sha256 mismatch"))
        );

        let mut document = committed();
        document["keys"][0]["key_id"] = Value::from("0".repeat(64));
        assert!(
            check_document(&document)
                .iter()
                .any(|issue| issue.contains("key_id is not hex"))
        );

        let mut document = committed();
        document["keys"][1]["public_key_b64"] = Value::from("AAAA");
        let issues = check_document(&document);
        assert!(
            issues
                .iter()
                .any(|issue| issue.contains("length does not fit"))
        );

        let mut document = committed();
        document["keys"][0]["public_key_b64"] = Value::from("not base64");
        assert!(
            check_document(&document)
                .iter()
                .any(|issue| issue.contains("not canonical base64"))
        );

        let mut document = committed();
        document["descriptor_example"]["authentication"]["signature"]["preimage"] =
            Value::from("agentciv-bbs-v1");
        document["descriptor_example"]["capabilities"] =
            serde_json::json!(["events.read", "messages.submit"]);
        document["descriptor_example"]["endpoints"]["events"] =
            Value::from("https://elsewhere.example/events");
        let issues = check_document(&document);
        assert!(
            issues
                .iter()
                .any(|issue| issue.contains("preimage must be"))
        );
        assert!(
            issues
                .iter()
                .any(|issue| issue.contains("auth.signature capability"))
        );
        assert!(
            issues
                .iter()
                .any(|issue| issue.contains("not on the canonical origin"))
        );

        let mut document = committed();
        document["format"] = Value::from("other");
        document["empty_body_sha256"] = Value::from("00");
        document["host"]["nonce_ttl_seconds"] = Value::from(1);
        document["cases"] = Value::Array(Vec::new());
        let issues = check_document(&document);
        for expected in [
            "format must be",
            "zero bytes",
            "nonce_ttl_seconds is shorter",
            "no cases",
            "both accepted and rejected",
        ] {
            assert!(
                issues.iter().any(|issue| issue.contains(expected)),
                "{expected}: {issues:#?}"
            );
        }

        let mut document = committed();
        let first = document["cases"][0].clone();
        document["cases"].as_array_mut().unwrap().push(first);
        case_mut(&mut document, "ed25519.submit.missing_nonce")["host_preimage_utf8"] =
            Value::from("x");
        case_mut(&mut document, "ed25519.submit.unknown_key")["signer"]["key"] =
            Value::from("nobody");
        let issues = check_document(&document);
        assert!(
            issues
                .iter()
                .any(|issue| issue.contains("duplicate case id"))
        );
        assert!(
            issues
                .iter()
                .any(|issue| issue.contains("must be null for a 400"))
        );
        assert!(
            issues
                .iter()
                .any(|issue| issue.contains("signer key is not listed"))
        );
    }

    #[test]
    fn missing_fields_are_reported_not_panicked() {
        let issues = check_document(&Value::Null);
        assert!(
            issues
                .iter()
                .any(|issue| issue.contains("missing string field"))
        );
        assert!(
            issues
                .iter()
                .any(|issue| issue.contains("missing integer field"))
        );
        assert!(
            issues
                .iter()
                .any(|issue| issue.contains("missing array field"))
        );
    }

    #[test]
    fn unsigned_requests_are_left_to_bearer_authentication() {
        assert_eq!(
            syntax_failure(&[], &[vec![], vec![], vec![], vec![], vec![]]),
            Some(Predicted::fail(401, "authentication_required", "unsigned"))
        );
    }

    /// A temporary repository root with the schemas, vectors, and problem fixtures.
    fn copied_root() -> tempfile::TempDir {
        let temporary = tempfile::tempdir().unwrap();
        for relative in [
            "schemas/world.schema.json",
            "schemas/problem.schema.json",
            VECTORS,
            "conformance/fixtures/signed-requests/problem-ambiguous-credentials.json",
            "conformance/fixtures/signed-requests/problem-invalid-signature-headers.json",
        ] {
            let target = temporary.path().join(relative);
            std::fs::create_dir_all(target.parent().unwrap()).unwrap();
            std::fs::copy(root().join(relative), target).unwrap();
        }
        temporary
    }

    #[test]
    fn problem_fixtures_are_validated_and_required() {
        let temporary = copied_root();
        assert!(
            check_signed_request_vectors(temporary.path())
                .unwrap()
                .is_empty()
        );
        let fixtures = temporary.path().join(PROBLEM_FIXTURES);
        let ambiguous = fixtures.join("problem-ambiguous-credentials.json");
        std::fs::write(
            &ambiguous,
            br#"{"type":"https://agentciv.io/problems/forbidden","title":"","status":403,"code":"forbidden"}"#,
        )
        .unwrap();
        std::fs::write(fixtures.join("notes.json"), b"{}").unwrap();
        std::fs::remove_file(fixtures.join("problem-invalid-signature-headers.json")).unwrap();
        let issues = check_signed_request_vectors(temporary.path()).unwrap();
        for expected in [
            "notes.json: not a problem fixture",
            "problem-ambiguous-credentials.json: code, status, or type",
            "missing problem fixture for invalid_signature_headers",
        ] {
            assert!(
                issues.iter().any(|issue| issue.contains(expected)),
                "{expected}: {issues:#?}"
            );
        }
        assert!(issues.iter().any(
            |issue| issue.contains("problem-ambiguous-credentials.json: ")
                && !issue.contains("code, status")
        ));
        std::fs::write(&ambiguous, b"not json").unwrap();
        assert!(check_signed_request_vectors(temporary.path()).is_err());
    }

    #[test]
    fn invalid_descriptor_is_reported_against_the_world_schema() {
        let temporary = copied_root();
        let vectors = temporary.path().join("conformance/vectors");
        let mut document = committed();
        document["descriptor_example"]["authentication"]["signature"]["algorithms"] =
            serde_json::json!(["rsa"]);
        std::fs::write(
            vectors.join("signed-request-vectors.json"),
            serde_json::to_vec(&document).unwrap(),
        )
        .unwrap();
        let issues = check_signed_request_vectors(temporary.path()).unwrap();
        assert!(
            issues
                .iter()
                .any(|issue| issue.contains("descriptor_example:"))
        );
        std::fs::remove_file(vectors.join("signed-request-vectors.json")).unwrap();
        assert!(check_signed_request_vectors(temporary.path()).is_err());
    }
}
