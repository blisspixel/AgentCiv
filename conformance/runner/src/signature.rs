//! Optional signed-request cases (`auth.signature`, docs/SIGNED_REQUESTS.md).
//!
//! These cases run only when discovery advertises `auth.signature` and the
//! operator supplies the private seed of an Ed25519 key registered to the
//! writer principal (and, optionally, of an ML-DSA-65 key and an RFC 10073
//! `ed25519+ml-dsa-65` composite key registered to the same principal). A
//! report that skips them says that the extension was not tested. The seeds are
//! used only to sign requests and are never reported.

use std::cell::Cell;
use std::fmt;
use std::time::{SystemTime, UNIX_EPOCH};

use ed25519_dalek::Signer as _;
use reqwest::Method;
use reqwest::blocking::RequestBuilder;
use reqwest::header::AUTHORIZATION;
use sha2::{Digest, Sha256, Sha512};

use super::*;

pub const SIGNATURE_CASES: [&str; 16] = [
    "signature.discovery",
    "signature.submit_valid",
    "signature.read_valid",
    "signature.retry_same_receipt",
    "signature.replay",
    "signature.binding",
    "signature.clock_skew",
    "signature.unknown_key",
    "signature.uniform_401",
    "signature.ambiguous",
    "signature.malformed",
    "signature.oversize",
    "signature.refusal_spends_nonce",
    "signature.key_expired",
    "signature.hybrid_valid",
    "signature.hybrid_component_invalid",
];
/// The cases that need the optional composite key.
const HYBRID_CASES: [&str; 2] = [
    "signature.hybrid_valid",
    "signature.hybrid_component_invalid",
];
/// RFC 10073 Section 2.2 prefix and the Section 6 label for `id-MLDSA65-Ed25519-SHA512`.
const COMPOSITE_PREFIX: &[u8] = b"CompositeAlgorithmSignatures2025";
const COMPOSITE_LABEL: &[u8] = b"COMPSIG-MLDSA65-Ed25519-SHA512";
const MLDSA65_SIGNATURE_LEN: usize = 3309;
/// The `not_after` printed for the optional expired key: already past on any host clock.
pub const EXPIRED_NOT_AFTER: &str = "2000-01-01T00:00:00Z";
use agentciv_archive::request_signing::{REQUEST_PREIMAGE_DOMAIN as DOMAIN, RequestPreimage};
const NOT_ADVERTISED: &str =
    "host does not advertise auth.signature; the signed-request extension was not tested";
const NO_SEED: &str = "auth.signature is advertised but no signing seed was supplied; the signed-request extension was not tested";
const NO_EXPIRED_SEED: &str = "no expired-key seed was supplied; key expiry was not tested";
const NO_HYBRID_SEED: &str =
    "no ed25519+ml-dsa-65 seed was supplied; composite signed requests were not tested";
const NO_DISCOVERY: &str = "signature discovery did not pass";
const NO_SUBMISSION: &str = "signed submission did not return a receipt";
const NONCE_HEADER: &str = "X-AgentCiv-Nonce";
const SIG_HEADER: &str = "X-AgentCiv-Sig";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Alg {
    Ed25519,
    MlDsa65,
    /// RFC 10073 `id-MLDSA65-Ed25519-SHA512` with an empty application context.
    Ed25519MlDsa65,
}

impl Alg {
    const fn tag(self) -> &'static str {
        match self {
            Self::Ed25519 => "ed25519",
            Self::MlDsa65 => "ml-dsa-65",
            Self::Ed25519MlDsa65 => "ed25519+ml-dsa-65",
        }
    }
}

/// How a composite signer builds `M'` and the ML-DSA-65 context. Only the
/// standard construction is valid; the others make negative requests.
#[derive(Clone, Copy)]
struct Construction {
    ml_dsa_context: &'static [u8],
}

const STANDARD: Construction = Construction {
    ml_dsa_context: COMPOSITE_LABEL,
};

/// RFC 10073 `M' = Prefix || Label || len(ctx) || ctx || SHA-512(M)` with an empty `ctx`.
fn composite_representative(message: &[u8]) -> Vec<u8> {
    let mut representative = COMPOSITE_PREFIX.to_vec();
    representative.extend_from_slice(COMPOSITE_LABEL);
    representative.push(0);
    representative.extend_from_slice(&Sha512::digest(message));
    representative
}

/// Private seeds for keys the operator registered to the writer principal.
///
/// `Debug` never prints the seed bytes.
#[derive(Clone)]
pub struct SigningSeeds {
    ed25519: [u8; 32],
    ml_dsa_65: Option<[u8; 32]>,
    /// An Ed25519 key registered to the writer with a `not_after` in the past.
    expired_ed25519: Option<[u8; 32]>,
    /// An RFC 10073 composite private key: the ML-DSA-65 seed, then the Ed25519 secret.
    hybrid: Option<([u8; 32], [u8; 32])>,
}

impl fmt::Debug for SigningSeeds {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("SigningSeeds")
            .field("ml_dsa_65", &self.ml_dsa_65.is_some())
            .field("expired_ed25519", &self.expired_ed25519.is_some())
            .field("hybrid", &self.hybrid.is_some())
            .finish_non_exhaustive()
    }
}

fn parse_seed(text: &str) -> Result<[u8; 32], String> {
    let text = text.trim();
    if text.len() != 64 || !text.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err("a signing seed must be 64 hexadecimal characters".to_owned());
    }
    let mut seed = [0_u8; 32];
    for (index, byte) in seed.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&text[index * 2..index * 2 + 2], 16)
            .map_err(|_| "a signing seed must be hexadecimal".to_owned())?;
    }
    Ok(seed)
}

impl SigningSeeds {
    /// Parse a 32-byte Ed25519 seed and an optional 32-byte ML-DSA-65 seed, each as hex.
    pub fn from_hex(ed25519: &str, ml_dsa_65: Option<&str>) -> Result<Self, String> {
        let ed25519 = parse_seed(ed25519)?;
        let ml_dsa_65 = ml_dsa_65.map(parse_seed).transpose()?;
        if ml_dsa_65 == Some(ed25519) {
            return Err("use distinct seeds for the two keys".to_owned());
        }
        Ok(Self {
            ed25519,
            ml_dsa_65,
            expired_ed25519: None,
            hybrid: None,
        })
    }

    /// Add an RFC 10073 `ed25519+ml-dsa-65` private key, as 128 hex characters
    /// (the 32-byte ML-DSA-65 seed, then the 32-byte Ed25519 secret), registered
    /// to the writer. This enables the `signature.hybrid_*` cases.
    pub fn with_hybrid(mut self, key: &str) -> Result<Self, String> {
        let key = key.trim();
        if key.len() != 128 {
            return Err("an ed25519+ml-dsa-65 key must be 128 hexadecimal characters".to_owned());
        }
        let ml_dsa = parse_seed(&key[..64])?;
        let ed25519 = parse_seed(&key[64..])?;
        let others = [Some(self.ed25519), self.ml_dsa_65, self.expired_ed25519];
        if ml_dsa == ed25519 || others.contains(&Some(ml_dsa)) || others.contains(&Some(ed25519)) {
            return Err("use distinct seeds for the composite key and the other keys".to_owned());
        }
        self.hybrid = Some((ml_dsa, ed25519));
        Ok(self)
    }

    fn hybrid(&self) -> Option<Key> {
        self.hybrid.map(|(seed, second)| Key {
            alg: Alg::Ed25519MlDsa65,
            seed,
            second,
        })
    }

    /// Add the seed of an Ed25519 key the operator registered to the writer with
    /// `not_after` already past, which enables `signature.key_expired`.
    pub fn with_expired_ed25519(mut self, seed: &str) -> Result<Self, String> {
        let seed = parse_seed(seed)?;
        let hybrid = self.hybrid.map(|(ml_dsa, ed25519)| [ml_dsa, ed25519]);
        if seed == self.ed25519
            || self.ml_dsa_65 == Some(seed)
            || hybrid.is_some_and(|parts| parts.contains(&seed))
        {
            return Err("use distinct seeds for the expired key and the other keys".to_owned());
        }
        self.expired_ed25519 = Some(seed);
        Ok(self)
    }

    fn expired(&self) -> Option<Key> {
        self.expired_ed25519
            .map(|seed| Key::single(Alg::Ed25519, seed))
    }

    fn keys(&self) -> Vec<Key> {
        let mut keys = vec![Key::single(Alg::Ed25519, self.ed25519)];
        if let Some(seed) = self.ml_dsa_65 {
            keys.push(Key::single(Alg::MlDsa65, seed));
        }
        keys
    }

    /// The public keys in the host credential form
    /// `{"alg": ..., "public_key_b64": ...}`, so an operator can register them.
    /// The expired key, when supplied, carries `not_after` set to [`EXPIRED_NOT_AFTER`].
    pub fn public_keys(&self) -> Value {
        let mut keys: Vec<Value> = self
            .keys()
            .iter()
            .chain(self.hybrid().iter())
            .map(|key| json!({"alg": key.alg.tag(), "public_key_b64": b64(&key.public_key())}))
            .collect();
        if let Some(key) = self.expired() {
            keys.push(json!({
                "alg": key.alg.tag(),
                "public_key_b64": b64(&key.public_key()),
                "not_after": EXPIRED_NOT_AFTER
            }));
        }
        Value::Array(keys)
    }

    /// Hex forms to withhold from a report if a host ever reflects them.
    pub(super) fn secrets(&self) -> Vec<String> {
        self.keys()
            .iter()
            .chain(self.expired().iter())
            .chain(self.hybrid().iter())
            .flat_map(|key| {
                let mut forms = vec![hex(&key.seed)];
                if key.alg == Alg::Ed25519MlDsa65 {
                    forms.push(hex(&key.second));
                    forms.push(format!("{}{}", hex(&key.seed), hex(&key.second)));
                }
                forms
                    .into_iter()
                    .flat_map(|lower| [lower.to_ascii_uppercase(), lower])
                    .collect::<Vec<_>>()
            })
            .collect()
    }
}

#[derive(Clone, Copy)]
struct Key {
    alg: Alg,
    /// The Ed25519 secret or ML-DSA-65 seed; for a composite, the ML-DSA-65 seed.
    seed: [u8; 32],
    /// For a composite, the Ed25519 secret; unused otherwise.
    second: [u8; 32],
}

fn ed25519_public(seed: &[u8; 32]) -> Vec<u8> {
    ed25519_dalek::SigningKey::from_bytes(seed)
        .verifying_key()
        .to_bytes()
        .to_vec()
}

fn ml_dsa_public(seed: [u8; 32]) -> Vec<u8> {
    use ml_dsa::{MlDsa65, Seed, SigningKey};
    SigningKey::<MlDsa65>::from_seed(&Seed::from(seed))
        .expanded_key()
        .verifying_key()
        .encode()
        .to_vec()
}

fn ml_dsa_sign(seed: [u8; 32], message: &[u8], context: &[u8]) -> Result<Vec<u8>, String> {
    use ml_dsa::{MlDsa65, Seed, SigningKey};
    SigningKey::<MlDsa65>::from_seed(&Seed::from(seed))
        .expanded_key()
        .sign_deterministic(message, context)
        .map(|signature| signature.encode().to_vec())
        .map_err(|_| "ML-DSA-65 signing failed".to_owned())
}

impl Key {
    const fn single(alg: Alg, seed: [u8; 32]) -> Self {
        Self {
            alg,
            seed,
            second: [0; 32],
        }
    }

    fn public_key(&self) -> Vec<u8> {
        match self.alg {
            Alg::Ed25519 => ed25519_public(&self.seed),
            Alg::MlDsa65 => ml_dsa_public(self.seed),
            Alg::Ed25519MlDsa65 => {
                let mut key = ml_dsa_public(self.seed);
                key.extend_from_slice(&ed25519_public(&self.second));
                key
            }
        }
    }

    fn key_id(&self) -> String {
        let mut input = self.alg.tag().as_bytes().to_vec();
        input.push(b':');
        input.extend_from_slice(&self.public_key());
        hex(&Sha256::digest(&input))
    }

    fn sign(&self, message: &[u8]) -> Result<Vec<u8>, String> {
        self.sign_with(message, STANDARD)
    }

    fn sign_with(&self, message: &[u8], construction: Construction) -> Result<Vec<u8>, String> {
        match self.alg {
            Alg::Ed25519 => Ok(ed25519_dalek::SigningKey::from_bytes(&self.seed)
                .sign(message)
                .to_bytes()
                .to_vec()),
            Alg::MlDsa65 => ml_dsa_sign(self.seed, message, b""),
            Alg::Ed25519MlDsa65 => {
                let representative = composite_representative(message);
                let mut signature =
                    ml_dsa_sign(self.seed, &representative, construction.ml_dsa_context)?;
                signature.extend_from_slice(
                    &ed25519_dalek::SigningKey::from_bytes(&self.second)
                        .sign(&representative)
                        .to_bytes(),
                );
                Ok(signature)
            }
        }
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// RFC 4648 standard base64 with padding.
fn b64(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let triple = [
            chunk[0],
            chunk.get(1).copied().unwrap_or(0),
            chunk.get(2).copied().unwrap_or(0),
        ];
        let value =
            (u32::from(triple[0]) << 16) | (u32::from(triple[1]) << 8) | u32::from(triple[2]);
        for (index, shift) in [18_u32, 12, 6, 0].into_iter().enumerate() {
            if index <= chunk.len() {
                out.push(char::from(ALPHABET[((value >> shift) & 0x3f) as usize]));
            } else {
                out.push('=');
            }
        }
    }
    out
}

fn now_unix() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| i64::try_from(elapsed.as_secs()).unwrap_or(i64::MAX))
        .unwrap_or(0)
}

/// The request-target in origin form, as reqwest sends this URL.
fn target_of(url: &Url) -> String {
    match url.query() {
        Some(query) => format!("{}?{query}", url.path()),
        None => url.path().to_owned(),
    }
}

/// What the signer commits to. Tampering cases change one field after signing.
struct Draft<'a> {
    key: Key,
    alg: &'static str,
    method: &'static str,
    world: &'a str,
    target: String,
    body: &'a [u8],
    ts: i64,
}

#[derive(Clone)]
struct Headers(Vec<(&'static str, String)>);

impl Headers {
    fn replace(&mut self, name: &str, value: String) {
        for (header, current) in &mut self.0 {
            if *header == name {
                *current = value.clone();
            }
        }
    }

    fn value(&self, name: &str) -> &str {
        self.0
            .iter()
            .find(|(header, _)| *header == name)
            .map_or("", |(_, value)| value.as_str())
    }
}

pub(super) struct SignatureInput<'a> {
    pub(super) client: &'a Client,
    pub(super) world: &'a Value,
    pub(super) events: &'a Url,
    pub(super) submit: &'a Url,
    pub(super) writer: Party<'a>,
    pub(super) reader: Party<'a>,
    pub(super) seeds: Option<&'a SigningSeeds>,
}

struct Run<'a> {
    client: &'a Client,
    world_id: &'a str,
    origin: String,
    skew: i64,
    events: &'a Url,
    submit: &'a Url,
    writer: Party<'a>,
    reader: Party<'a>,
    keys: Vec<Key>,
    expired: Option<Key>,
    hybrid: Option<Key>,
    entropy: [u8; 32],
    counter: Cell<u64>,
    world: &'a Value,
}

pub(super) fn advertised(world: &Value) -> bool {
    world
        .get("capabilities")
        .and_then(Value::as_array)
        .is_some_and(|items| items.iter().any(|item| item == "auth.signature"))
}

pub(super) fn run(input: &SignatureInput<'_>, cases: &mut Vec<Case>) {
    if !advertised(input.world) {
        cases.extend(SIGNATURE_CASES.map(|id| Case::skipped_optional(id, NOT_ADVERTISED)));
        return;
    }
    let Some(seeds) = input.seeds else {
        cases.extend(SIGNATURE_CASES.map(|id| Case::skipped_optional(id, NO_SEED)));
        return;
    };
    let keys = seeds.keys();
    let mut listed = keys.clone();
    listed.extend(seeds.hybrid());
    let (origin, skew) = match check_discovery(input.world, input.events, input.submit, &listed) {
        Ok(found) => found,
        Err(detail) => {
            cases.push(Case::failed("signature.discovery", detail));
            skip_ids(cases, &SIGNATURE_CASES[1..], NO_DISCOVERY);
            return;
        }
    };
    cases.push(Case::passed("signature.discovery"));
    let mut entropy_input = seeds.ed25519.to_vec();
    entropy_input.extend_from_slice(&std::process::id().to_be_bytes());
    entropy_input.extend_from_slice(
        &SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|elapsed| elapsed.as_nanos())
            .unwrap_or(0)
            .to_be_bytes(),
    );
    let run = Run {
        client: input.client,
        world_id: input.world["id"].as_str().unwrap_or_default(),
        origin,
        skew,
        events: input.events,
        submit: input.submit,
        writer: input.writer,
        reader: input.reader,
        keys,
        expired: seeds.expired(),
        hybrid: seeds.hybrid(),
        entropy: Sha256::digest(&entropy_input).into(),
        counter: Cell::new(0),
        world: input.world,
    };
    run.cases(cases);
}

fn check_discovery(
    world: &Value,
    events: &Url,
    submit: &Url,
    keys: &[Key],
) -> Result<(String, i64), String> {
    let authentication = &world["authentication"];
    if authentication["events"] != "bearer" || authentication["submit"] != "bearer" {
        return Err("authentication.events and authentication.submit must stay bearer".to_owned());
    }
    let descriptor = authentication
        .get("signature")
        .filter(|value| value.is_object())
        .ok_or("auth.signature is advertised without authentication.signature")?;
    if descriptor["preimage"] != DOMAIN {
        return Err(format!(
            "authentication.signature.preimage must be {DOMAIN}"
        ));
    }
    let algorithms: Vec<&str> = descriptor["algorithms"]
        .as_array()
        .ok_or("authentication.signature.algorithms is missing")?
        .iter()
        .filter_map(Value::as_str)
        .collect();
    if algorithms.is_empty()
        || algorithms
            .iter()
            .any(|alg| !matches!(*alg, "ed25519" | "ml-dsa-65" | "ed25519+ml-dsa-65"))
    {
        return Err("authentication.signature.algorithms must list registered tags".to_owned());
    }
    for key in keys {
        if !algorithms.contains(&key.alg.tag()) {
            return Err(format!(
                "a seed was supplied for {} but the host does not list it",
                key.alg.tag()
            ));
        }
    }
    let origin = descriptor["canonical_origin"]
        .as_str()
        .ok_or("authentication.signature.canonical_origin is missing")?;
    for endpoint in [events, submit] {
        if origin != endpoint.origin().ascii_serialization() {
            return Err(
                "canonical_origin is not the origin of the advertised endpoints".to_owned(),
            );
        }
    }
    let skew = descriptor["clock_skew_seconds"]
        .as_i64()
        .filter(|skew| (1..=300).contains(skew))
        .ok_or("clock_skew_seconds must be from 1 to 300")?;
    descriptor["nonce_ttl_seconds"]
        .as_i64()
        .filter(|ttl| (skew..=86_400).contains(ttl))
        .ok_or("nonce_ttl_seconds must be at least clock_skew_seconds and at most 86400")?;
    let world_id = world["id"].as_str().unwrap_or_default();
    if world_id.contains(['\n', '\r']) {
        return Err("a world id with a line break cannot offer signed requests".to_owned());
    }
    Ok((origin.to_owned(), skew))
}

/// Scheme names from every `WWW-Authenticate` value, lowercased.
fn challenge_schemes(response: &Response) -> Vec<String> {
    let mut schemes = Vec::new();
    for value in response.headers().get_all(WWW_AUTHENTICATE) {
        let Ok(text) = value.to_str() else {
            continue;
        };
        let mut quoted = false;
        let mut start = 0;
        let mut pieces = Vec::new();
        for (index, character) in text.char_indices() {
            match character {
                '"' => quoted = !quoted,
                ',' if !quoted => {
                    pieces.push(&text[start..index]);
                    start = index + 1;
                }
                _ => {}
            }
        }
        pieces.push(&text[start..]);
        for piece in pieces {
            let token = piece.trim().split(' ').next().unwrap_or_default();
            if !token.is_empty() && !token.contains('=') {
                schemes.push(token.to_ascii_lowercase());
            }
        }
    }
    schemes
}

fn read_raw_body(response: Response) -> Result<(Option<String>, Vec<u8>), String> {
    let media_type = response
        .headers()
        .get(CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.split(';').next())
        .map(|value| value.trim().to_owned());
    let mut body = Vec::new();
    response
        .take(MAX_RESPONSE_BYTES + 1)
        .read_to_end(&mut body)
        .map_err(|error| format!("could not read response: {error}"))?;
    if body.len() as u64 > MAX_RESPONSE_BYTES {
        return Err("response exceeds 1 MiB runner limit".to_owned());
    }
    Ok((media_type, body))
}

/// A `401 authentication_required` with both challenges. Returns the body bytes.
fn expect_signed_401(response: Response) -> Result<Vec<u8>, String> {
    if response.status() != StatusCode::UNAUTHORIZED {
        return Err(format!("expected HTTP 401, got {}", response.status()));
    }
    if !has_no_store(&response) {
        return Err("unauthorized response is missing Cache-Control: no-store".to_owned());
    }
    let schemes = challenge_schemes(&response);
    if !schemes.iter().any(|scheme| scheme == "bearer")
        || !schemes.iter().any(|scheme| scheme == "agentciv-sig")
    {
        return Err("401 does not carry both Bearer and AgentCiv-Sig challenges".to_owned());
    }
    let (media_type, body) = read_raw_body(response)?;
    if media_type.as_deref() != Some("application/problem+json") {
        return Err("expected Content-Type: application/problem+json".to_owned());
    }
    let problem: Value =
        serde_json::from_slice(&body).map_err(|error| format!("invalid JSON response: {error}"))?;
    validate(PROBLEM_SCHEMA, &problem)?;
    if problem["status"] != 401 || problem["code"] != "authentication_required" {
        return Err("problem status or code does not match authentication failure".to_owned());
    }
    Ok(body)
}

/// Sign the ten-line `agentciv-commons-req-v1` preimage and return the five headers.
fn signed_headers(origin: &str, draft: &Draft<'_>, nonce: String) -> Result<Headers, String> {
    let key_id = draft.key.key_id();
    let ts = draft.ts.to_string();
    let preimage = RequestPreimage {
        method: draft.method,
        origin,
        world: draft.world,
        target: &draft.target,
        key_id: &key_id,
        alg: draft.alg,
        ts: &ts,
        nonce: &nonce,
        body_sha256: &hex(&Sha256::digest(draft.body)),
    }
    .to_bytes();
    let signature = draft.key.sign(&preimage)?;
    Ok(Headers(vec![
        ("X-AgentCiv-Key-Id", key_id),
        ("X-AgentCiv-Alg", draft.alg.to_owned()),
        ("X-AgentCiv-Ts", ts),
        (NONCE_HEADER, nonce),
        (SIG_HEADER, b64(&signature)),
    ]))
}

/// Headers of one validly signed `GET` of `url` by the writer's first registered key, for a
/// case outside this module that must show a signed request changes nothing.
pub(super) fn signed_get(
    seeds: &SigningSeeds,
    world: &Value,
    url: &Url,
) -> Result<Vec<(&'static str, String)>, String> {
    let origin = world["authentication"]["signature"]["canonical_origin"]
        .as_str()
        .ok_or("signature canonical_origin is missing")?;
    let key = seeds.keys()[0];
    let mut entropy = seeds.ed25519.to_vec();
    entropy.extend_from_slice(&std::process::id().to_be_bytes());
    entropy.extend_from_slice(
        &SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|elapsed| elapsed.as_nanos())
            .unwrap_or(0)
            .to_be_bytes(),
    );
    let draft = Draft {
        key,
        alg: key.alg.tag(),
        method: "GET",
        world: world["id"].as_str().unwrap_or_default(),
        target: target_of(url),
        body: b"",
        ts: now_unix(),
    };
    let nonce = hex(&Sha256::digest(&entropy)[..16]);
    Ok(signed_headers(origin, &draft, nonce)?.0)
}

fn labelled<T>(label: &str, result: Result<T, String>) -> Result<T, String> {
    result.map_err(|detail| format!("{label}: {detail}"))
}

impl Run<'_> {
    fn nonce(&self) -> String {
        let count = self.counter.get();
        self.counter.set(count + 1);
        let mut input = b"nonce".to_vec();
        input.extend_from_slice(&self.entropy);
        input.extend_from_slice(&count.to_be_bytes());
        hex(&Sha256::digest(&input)[..16])
    }

    /// A key that is not registered: derived from secret entropy, so it is fresh per run.
    fn fresh_key(&self, alg: Alg) -> Key {
        let mut input = b"unregistered".to_vec();
        input.extend_from_slice(&self.entropy);
        input.extend_from_slice(self.nonce().as_bytes());
        let seed: [u8; 32] = Sha256::digest(&input).into();
        Key {
            alg,
            seed,
            second: Sha256::digest(seed).into(),
        }
    }

    fn primary(&self) -> Key {
        self.keys[0]
    }

    fn draft<'b>(&'b self, key: Key, method: &'static str, url: &Url, body: &'b [u8]) -> Draft<'b> {
        Draft {
            key,
            alg: key.alg.tag(),
            method,
            world: self.world_id,
            target: target_of(url),
            body,
            ts: now_unix(),
        }
    }

    fn sign(&self, draft: &Draft<'_>) -> Result<Headers, String> {
        signed_headers(&self.origin, draft, self.nonce())
    }

    fn request(&self, method: &'static str, url: &Url, headers: &Headers) -> RequestBuilder {
        let method = if method == "POST" {
            Method::POST
        } else {
            Method::GET
        };
        let mut request = self.client.request(method.clone(), url.clone());
        request = if method == Method::POST {
            request.header(CONTENT_TYPE, "application/json")
        } else {
            request.header(ACCEPT, "application/json")
        };
        for (name, value) in &headers.0 {
            request = request.header(*name, value);
        }
        request
    }

    fn send(
        &self,
        method: &'static str,
        url: &Url,
        headers: &Headers,
        body: &[u8],
    ) -> Result<Response, String> {
        let mut request = self.request(method, url, headers);
        if method == "POST" {
            request = request.body(body.to_vec());
        }
        request
            .send()
            .map_err(|error| format!("signed request failed: {error}"))
    }

    fn message(&self, id: &str, from: &str) -> Vec<u8> {
        json!({
            "protocol_version": "0.1-draft",
            "type": "message",
            "id": id,
            "world": self.world_id,
            "from": from,
            "to": [from],
            "body": {"text": id}
        })
        .to_string()
        .into_bytes()
    }

    fn cursor(&self) -> Result<String, String> {
        let page = check_page_value(
            read_events(self.client, self.events, self.writer.token, None)?,
            self.world_id,
        )?;
        page["next_cursor"]
            .as_str()
            .map(str::to_owned)
            .ok_or_else(|| "event page has no next_cursor".to_owned())
    }

    fn signed_read(&self, key: Key) -> Result<(Url, Headers), String> {
        let draft = self.draft(key, "GET", self.events, b"");
        Ok((self.events.clone(), self.sign(&draft)?))
    }

    fn cases(&self, cases: &mut Vec<Case>) {
        let submitted = self.submit_valid();
        let recorded = match submitted {
            Ok(recorded) => {
                cases.push(Case::passed("signature.submit_valid"));
                Some(recorded)
            }
            Err(detail) => {
                cases.push(Case::failed("signature.submit_valid", detail));
                None
            }
        };
        cases.push(result_case("signature.read_valid", self.read_valid()));
        match &recorded {
            Some(recorded) => {
                cases.push(result_case(
                    "signature.retry_same_receipt",
                    self.retry(recorded),
                ));
                cases.push(result_case("signature.replay", self.replay(recorded)));
            }
            None => skip_ids(
                cases,
                &["signature.retry_same_receipt", "signature.replay"],
                NO_SUBMISSION,
            ),
        }
        cases.push(result_case("signature.binding", self.binding()));
        cases.push(result_case("signature.clock_skew", self.clock_skew()));
        cases.push(result_case("signature.unknown_key", self.unknown_key()));
        cases.push(result_case("signature.uniform_401", self.uniform_401()));
        cases.push(result_case("signature.ambiguous", self.ambiguous()));
        cases.push(result_case("signature.malformed", self.malformed()));
        cases.push(result_case("signature.oversize", self.oversize()));
        cases.push(result_case(
            "signature.refusal_spends_nonce",
            self.refusal_spends_nonce(),
        ));
        cases.push(match self.expired {
            Some(key) => result_case("signature.key_expired", self.key_expired(key)),
            None => Case::skipped_optional("signature.key_expired", NO_EXPIRED_SEED),
        });
        match self.hybrid {
            Some(key) => {
                cases.push(result_case(
                    "signature.hybrid_valid",
                    self.hybrid_valid(key),
                ));
                cases.push(result_case(
                    "signature.hybrid_component_invalid",
                    self.hybrid_component_invalid(key),
                ));
            }
            None => cases.extend(HYBRID_CASES.map(|id| Case::skipped_optional(id, NO_HYBRID_SEED))),
        }
    }

    fn submit_valid(&self) -> Result<Recorded, String> {
        let mut first = None;
        for key in &self.keys {
            let id = format!("message:signature-{}", key.alg.tag());
            let body = self.message(&id, self.writer.principal);
            let headers = self.sign(&self.draft(*key, "POST", self.submit, &body))?;
            let receipt = labelled(
                key.alg.tag(),
                self.send("POST", self.submit, &headers, &body)
                    .and_then(|response| check_receipt(response, self.world_id, &id)),
            )?;
            first.get_or_insert(Recorded {
                body,
                headers,
                receipt,
            });
        }
        first.ok_or_else(|| "no signing key was configured".to_owned())
    }

    /// A signed read acts as the writer: it returns the events a bearer read of the
    /// same target returns.
    fn read_valid(&self) -> Result<(), String> {
        let cursor = self.cursor()?;
        let mut url = self.events.clone();
        url.query_pairs_mut().append_pair("after", &cursor);
        let bearer = check_page(
            read_events(self.client, self.events, self.writer.token, Some(&cursor))?,
            self.world_id,
        )?;
        for key in &self.keys {
            let headers = self.sign(&self.draft(*key, "GET", &url, b""))?;
            let page = labelled(
                key.alg.tag(),
                self.send("GET", &url, &headers, b"")
                    .and_then(|response| check_page(response, self.world_id)),
            )?;
            if page["events"] != bearer["events"] {
                return Err(
                    "a signed read returned different events than the writer's bearer read"
                        .to_owned(),
                );
            }
        }
        Ok(())
    }

    fn retry(&self, recorded: &Recorded) -> Result<(), String> {
        let headers =
            self.sign(&self.draft(self.primary(), "POST", self.submit, &recorded.body))?;
        if headers.value(NONCE_HEADER) == recorded.headers.value(NONCE_HEADER) {
            return Err("runner reused a nonce".to_owned());
        }
        let id = recorded.receipt["record_id"].as_str().unwrap_or_default();
        let receipt = self
            .send("POST", self.submit, &headers, &recorded.body)
            .and_then(|response| check_receipt(response, self.world_id, id))?;
        if receipt != recorded.receipt {
            return Err("a re-signed byte-identical retry returned a different receipt".to_owned());
        }
        Ok(())
    }

    fn replay(&self, recorded: &Recorded) -> Result<(), String> {
        self.send("POST", self.submit, &recorded.headers, &recorded.body)
            .and_then(expect_signed_401)
            .map(drop)
    }

    fn binding(&self) -> Result<(), String> {
        let key = self.primary();
        let signed_body = self.message("message:signature-body-signed", self.writer.principal);
        let sent_body = self.message("message:signature-body-sent", self.writer.principal);
        let headers = self.sign(&self.draft(key, "POST", self.submit, &signed_body))?;
        labelled(
            "body",
            self.send("POST", self.submit, &headers, &sent_body)
                .and_then(expect_signed_401),
        )?;
        let body = self.message("message:signature-path", self.writer.principal);
        let mut draft = self.draft(key, "POST", self.submit, &body);
        draft.target = format!("{}-tampered", draft.target);
        let headers = self.sign(&draft)?;
        labelled(
            "path",
            self.send("POST", self.submit, &headers, &body)
                .and_then(expect_signed_401),
        )?;
        let mut queried = self.events.clone();
        queried
            .query_pairs_mut()
            .append_pair("after", &self.cursor()?);
        let headers = self.sign(&self.draft(key, "GET", self.events, b""))?;
        labelled(
            "query",
            self.send("GET", &queried, &headers, b"")
                .and_then(expect_signed_401),
        )?;
        let other_world = format!("{}-elsewhere", self.world_id);
        let mut draft = self.draft(key, "GET", self.events, b"");
        draft.world = &other_world;
        let headers = self.sign(&draft)?;
        labelled(
            "world",
            self.send("GET", self.events, &headers, b"")
                .and_then(expect_signed_401),
        )
        .map(drop)
    }

    fn clock_skew(&self) -> Result<(), String> {
        let margin = self.skew + 60;
        for (label, offset) in [("stale", -margin), ("future", margin)] {
            let mut draft = self.draft(self.primary(), "GET", self.events, b"");
            draft.ts += offset;
            let headers = self.sign(&draft)?;
            labelled(
                label,
                self.send("GET", self.events, &headers, b"")
                    .and_then(expect_signed_401),
            )?;
        }
        Ok(())
    }

    fn unknown_key(&self) -> Result<(), String> {
        let body = self.message("message:signature-unknown-key", self.writer.principal);
        let headers =
            self.sign(&self.draft(self.fresh_key(Alg::Ed25519), "POST", self.submit, &body))?;
        self.send("POST", self.submit, &headers, &body)
            .and_then(expect_signed_401)
            .map(drop)
    }

    /// Several verification failures return byte-identical bodies. Timestamp
    /// failures are excluded because a host MAY say the timestamp is outside the window.
    fn uniform_401(&self) -> Result<(), String> {
        let key = self.primary();
        let mut bodies: Vec<(&str, Vec<u8>)> = Vec::new();
        let (url, headers) = self.signed_read(self.fresh_key(Alg::Ed25519))?;
        bodies.push((
            "unknown key",
            self.send("GET", &url, &headers, b"")
                .and_then(expect_signed_401)?,
        ));
        let (url, mut headers) = self.signed_read(key)?;
        let mut signature = headers.value(SIG_HEADER).as_bytes().to_vec();
        signature[0] = if signature[0] == b'A' { b'B' } else { b'A' };
        headers.replace(SIG_HEADER, String::from_utf8(signature).unwrap_or_default());
        bodies.push((
            "bad signature",
            self.send("GET", &url, &headers, b"")
                .and_then(expect_signed_401)?,
        ));
        let (url, headers) = self.signed_read(key)?;
        check_page(self.send("GET", &url, &headers, b"")?, self.world_id)?;
        bodies.push((
            "reused nonce",
            self.send("GET", &url, &headers, b"")
                .and_then(expect_signed_401)?,
        ));
        let mut draft = self.draft(self.fresh_key(Alg::MlDsa65), "GET", self.events, b"");
        draft.alg = Alg::MlDsa65.tag();
        let mut headers = self.sign(&draft)?;
        headers.replace("X-AgentCiv-Key-Id", key.key_id());
        bodies.push((
            "algorithm mismatch",
            self.send("GET", self.events, &headers, b"")
                .and_then(expect_signed_401)?,
        ));
        let other_world = format!("{}-elsewhere", self.world_id);
        let mut draft = self.draft(key, "GET", self.events, b"");
        draft.world = &other_world;
        let headers = self.sign(&draft)?;
        bodies.push((
            "wrong world",
            self.send("GET", self.events, &headers, b"")
                .and_then(expect_signed_401)?,
        ));
        if let Some((label, _)) = bodies.iter().find(|(_, body)| *body != bodies[0].1) {
            return Err(format!(
                "the {label} 401 body differs from the {} 401 body",
                bodies[0].0
            ));
        }
        let unauthenticated = self
            .client
            .get(self.events.clone())
            .header(ACCEPT, "application/json")
            .send()
            .map_err(|error| format!("unauthenticated request failed: {error}"))?;
        labelled("no credential", expect_signed_401(unauthenticated)).map(drop)
    }

    fn ambiguous(&self) -> Result<(), String> {
        let (url, headers) = self.signed_read(self.primary())?;
        let response = self
            .request("GET", &url, &headers)
            .header(AUTHORIZATION, format!("Bearer {}", self.writer.token))
            .send()
            .map_err(|error| format!("ambiguous request failed: {error}"))?;
        expect_problem(response, StatusCode::BAD_REQUEST, "ambiguous_credentials")?;
        labelled(
            "the same signature without a bearer token, showing neither scheme was tried",
            self.send("GET", &url, &headers, b"")
                .and_then(|response| check_page(response, self.world_id)),
        )
        .map(drop)
    }

    fn malformed(&self) -> Result<(), String> {
        let key = self.primary();
        let expect = |label: &str, response: Result<Response, String>| {
            labelled(
                label,
                response.and_then(|response| {
                    expect_problem(
                        response,
                        StatusCode::BAD_REQUEST,
                        "invalid_signature_headers",
                    )
                }),
            )
        };
        let (url, headers) = self.signed_read(key)?;
        let missing = Headers(
            headers
                .0
                .iter()
                .filter(|(name, _)| *name != NONCE_HEADER)
                .cloned()
                .collect(),
        );
        expect("missing nonce", self.send("GET", &url, &missing, b""))?;
        let (url, mut repeated) = self.signed_read(key)?;
        let nonce = repeated.value(NONCE_HEADER).to_owned();
        repeated.0.push((NONCE_HEADER, nonce));
        expect("repeated nonce", self.send("GET", &url, &repeated, b""))?;
        let (url, mut unpadded) = self.signed_read(key)?;
        let trimmed = unpadded.value(SIG_HEADER).trim_end_matches('=').to_owned();
        if trimmed.len() == unpadded.value(SIG_HEADER).len() {
            return Err("signature encoding had no padding to remove".to_owned());
        }
        unpadded.replace(SIG_HEADER, trimmed);
        expect("unpadded base64", self.send("GET", &url, &unpadded, b""))?;
        for _ in 0..64 {
            let (url, mut headers) = self.signed_read(key)?;
            let standard = headers.value(SIG_HEADER).to_owned();
            if !standard.contains(['+', '/']) {
                continue;
            }
            headers.replace(SIG_HEADER, standard.replace('+', "-").replace('/', "_"));
            return expect("base64url", self.send("GET", &url, &headers, b""));
        }
        Err("no signature with a base64url-distinct character was produced".to_owned())
    }

    fn oversize(&self) -> Result<(), String> {
        let body = oversized_body(self.world)?;
        let headers = self.sign(&self.draft(self.primary(), "POST", self.submit, &body))?;
        self.send("POST", self.submit, &headers, &body)
            .and_then(|response| {
                expect_problem(response, StatusCode::PAYLOAD_TOO_LARGE, "payload_too_large")
            })
    }

    fn refusal_spends_nonce(&self) -> Result<(), String> {
        let body = self.message("message:signature-refused", self.reader.principal);
        let headers = self.sign(&self.draft(self.primary(), "POST", self.submit, &body))?;
        labelled(
            "from another principal",
            self.send("POST", self.submit, &headers, &body)
                .and_then(|response| expect_problem(response, StatusCode::FORBIDDEN, "forbidden")),
        )?;
        labelled(
            "replay after the refusal",
            self.send("POST", self.submit, &headers, &body)
                .and_then(expect_signed_401),
        )
        .map(drop)
    }

    /// A valid signature by a key whose `not_after` has passed gets the same
    /// 401 body as a key that was never registered.
    fn key_expired(&self, expired: Key) -> Result<(), String> {
        let body = self.message("message:signature-expired-key", self.writer.principal);
        let headers = self.sign(&self.draft(expired, "POST", self.submit, &body))?;
        let refused = labelled(
            "expired key",
            self.send("POST", self.submit, &headers, &body)
                .and_then(expect_signed_401),
        )?;
        let unknown = self.fresh_key(Alg::Ed25519);
        let headers = self.sign(&self.draft(unknown, "POST", self.submit, &body))?;
        let unregistered = labelled(
            "unknown key",
            self.send("POST", self.submit, &headers, &body)
                .and_then(expect_signed_401),
        )?;
        if refused != unregistered {
            return Err(
                "the expired-key 401 body differs from the unknown-key 401 body".to_owned(),
            );
        }
        Ok(())
    }
}

impl Run<'_> {
    /// A composite-signed submission and a composite-signed read with a query.
    fn hybrid_valid(&self, key: Key) -> Result<(), String> {
        let id = "message:signature-hybrid";
        let body = self.message(id, self.writer.principal);
        let headers = self.sign(&self.draft(key, "POST", self.submit, &body))?;
        labelled(
            "submit",
            self.send("POST", self.submit, &headers, &body)
                .and_then(|response| check_receipt(response, self.world_id, id)),
        )?;
        let cursor = self.cursor()?;
        let mut url = self.events.clone();
        url.query_pairs_mut().append_pair("after", &cursor);
        let bearer = check_page(
            read_events(self.client, self.events, self.writer.token, Some(&cursor))?,
            self.world_id,
        )?;
        let headers = self.sign(&self.draft(key, "GET", &url, b""))?;
        let page = labelled(
            "read",
            self.send("GET", &url, &headers, b"")
                .and_then(|response| check_page(response, self.world_id)),
        )?;
        if page["events"] != bearer["events"] {
            return Err(
                "a composite-signed read returned different events than the writer's bearer read"
                    .to_owned(),
            );
        }
        Ok(())
    }

    /// One component invalid, swapped components, the wrong ML-DSA-65 context,
    /// and a stripped ML-DSA-65 component each get the same `401` body as an
    /// unknown key; a truncated composite signature is a `400`.
    fn hybrid_component_invalid(&self, key: Key) -> Result<(), String> {
        let mut bodies: Vec<(&str, Vec<u8>)> = Vec::new();
        let (url, headers) = self.signed_read(self.fresh_key(Alg::Ed25519MlDsa65))?;
        bodies.push((
            "unknown key",
            self.send("GET", &url, &headers, b"")
                .and_then(expect_signed_401)?,
        ));
        let mutations: [(&str, Mutation); 3] = [
            ("ML-DSA-65 component invalid", |raw| raw[0] ^= 1),
            ("Ed25519 component invalid", |raw| {
                raw[MLDSA65_SIGNATURE_LEN] ^= 1;
            }),
            ("components swapped", |raw| {
                raw.rotate_left(MLDSA65_SIGNATURE_LEN);
            }),
        ];
        for (label, mutate) in mutations {
            let draft = self.draft(key, "GET", self.events, b"");
            let nonce = self.nonce();
            let mut headers = signed_headers(&self.origin, &draft, nonce)?;
            let mut raw = canonical_signature(&headers)?;
            mutate(&mut raw);
            headers.replace(SIG_HEADER, b64(&raw));
            bodies.push((
                label,
                labelled(
                    label,
                    self.send("GET", self.events, &headers, b"")
                        .and_then(expect_signed_401),
                )?,
            ));
        }
        let draft = self.draft(key, "GET", self.events, b"");
        let mut headers = signed_headers(&self.origin, &draft, self.nonce())?;
        let preimage = preimage_of(&self.origin, &draft, &headers);
        let empty_context = Construction {
            ml_dsa_context: b"",
        };
        headers.replace(SIG_HEADER, b64(&key.sign_with(&preimage, empty_context)?));
        bodies.push((
            "ML-DSA-65 empty context",
            labelled(
                "ML-DSA-65 empty context",
                self.send("GET", self.events, &headers, b"")
                    .and_then(expect_signed_401),
            )?,
        ));
        let mut stripped = self.sign(&self.draft(key, "GET", self.events, b""))?;
        let raw = canonical_signature(&stripped)?;
        stripped.replace("X-AgentCiv-Alg", Alg::MlDsa65.tag().to_owned());
        stripped.replace(SIG_HEADER, b64(&raw[..MLDSA65_SIGNATURE_LEN]));
        bodies.push((
            "ML-DSA-65 component presented as ml-dsa-65",
            labelled(
                "stripped component",
                self.send("GET", self.events, &stripped, b"")
                    .and_then(expect_signed_401),
            )?,
        ));
        if let Some((label, _)) = bodies.iter().find(|(_, body)| *body != bodies[0].1) {
            return Err(format!(
                "the {label} 401 body differs from the unknown-key 401 body"
            ));
        }
        let mut truncated = self.sign(&self.draft(key, "GET", self.events, b""))?;
        let raw = canonical_signature(&truncated)?;
        truncated.replace(SIG_HEADER, b64(&raw[..raw.len() - 1]));
        labelled(
            "truncated",
            self.send("GET", self.events, &truncated, b"")
                .and_then(|response| {
                    expect_problem(
                        response,
                        StatusCode::BAD_REQUEST,
                        "invalid_signature_headers",
                    )
                }),
        )
    }
}

/// A change to raw composite signature bytes that must make verification fail.
type Mutation = fn(&mut Vec<u8>);

/// Decode the signature header this runner produced.
fn canonical_signature(headers: &Headers) -> Result<Vec<u8>, String> {
    let text = headers.value(SIG_HEADER);
    let decoded = b64_decode(text).ok_or("runner produced a malformed signature header")?;
    Ok(decoded)
}

/// The preimage the signed headers commit to, rebuilt from the draft.
fn preimage_of(origin: &str, draft: &Draft<'_>, headers: &Headers) -> Vec<u8> {
    RequestPreimage {
        method: draft.method,
        origin,
        world: draft.world,
        target: &draft.target,
        key_id: headers.value("X-AgentCiv-Key-Id"),
        alg: draft.alg,
        ts: headers.value("X-AgentCiv-Ts"),
        nonce: headers.value(NONCE_HEADER),
        body_sha256: &hex(&Sha256::digest(draft.body)),
    }
    .to_bytes()
}

/// Decode standard padded base64 produced by [`b64`].
fn b64_decode(text: &str) -> Option<Vec<u8>> {
    if !text.len().is_multiple_of(4) {
        return None;
    }
    let mut out = Vec::with_capacity(text.len() / 4 * 3);
    for chunk in text.as_bytes().chunks(4) {
        let mut value = 0_u32;
        let mut padding = 0;
        for byte in chunk {
            value <<= 6;
            if *byte == b'=' {
                padding += 1;
            } else {
                value |= u32::try_from(ALPHABET.iter().position(|item| item == byte)?).ok()?;
            }
        }
        let bytes = value.to_be_bytes();
        out.extend_from_slice(&bytes[1..4 - padding]);
    }
    Some(out)
}

struct Recorded {
    body: Vec<u8>,
    headers: Headers,
    receipt: Value,
}

#[cfg(test)]
mod tests;
