//! Optional `discovery.peers` checks (`docs/PEER_LIST.md`): the descriptor names an
//! unauthenticated list endpoint and the room's keys, the served bytes are a current list
//! signed by one of those keys for this world and origin, no credential changes them, and
//! other methods are refused. A bounded observation watches one list expire.
//!
//! The list itself is judged by `agentciv_archive::peer_list`, the workspace's one
//! implementation of the list checks, with this runner's own signature backend. The runner
//! reads only the publishing room: it fetches no listed URL, and a passing report says nothing
//! about any listed room. A list is the signer's statement, not endorsement.
use std::time::{SystemTime, UNIX_EPOCH};

use agentciv_archive::peer_list::{
    MAX_PEER_LIST_BYTES, PeerListError, PeerListOptions, PeerListReport, verify_peer_list_bytes,
};
use agentciv_archive::seal::{
    SealAlgorithm, SealError, SealVerifier, compute_key_id, decode_base64_canonical,
};
use agentciv_archive::timestamp::parse_utc_seconds;
use reqwest::Method;
use reqwest::blocking::RequestBuilder;
use reqwest::header::{ALLOW, AUTHORIZATION, CONTENT_LENGTH, ETAG};
use sha2::{Digest, Sha256, Sha512};

use super::*;

pub const PEERS_CASES: [&str; 8] = [
    "peers.discovery",
    "peers.fetch",
    "peers.entries",
    "peers.binding",
    "peers.signature",
    "peers.freshness",
    "peers.credential_independent",
    "peers.methods",
];
pub const PEERS_EXPIRY_CASES: [&str; 4] = [
    "peers_expiry.setup",
    "peers_expiry.max_age",
    "peers_expiry.not_found",
    "peers_expiry.withdrawn",
];
const CAPABILITY: &str = "discovery.peers";
const PEERS_PATH: &str = "/.well-known/agentciv-peers.json";
/// Longest cache lifetime a host may state for a list.
const MAX_CACHE_SECONDS: i64 = 3600;
/// Longest remaining lifetime the bounded expiry observation will wait out.
const MAX_EXPIRY_WAIT_SECONDS: i64 = 60;
const NOT_ADVERTISED: &str =
    "discovery.peers is not advertised; the peer list extension was not tested";
const NO_DISCOVERY: &str = "peer list discovery did not pass";
const NO_FETCH: &str = "the peer list could not be fetched";
const EARLIER_CHECK: &str = "an earlier peer list check did not pass";
const COMPOSITE_PREFIX: &[u8] = b"CompositeAlgorithmSignatures2025";
const COMPOSITE_LABEL: &[u8] = b"COMPSIG-MLDSA65-Ed25519-SHA512";
const MLDSA65_PUBLIC_KEY_LEN: usize = 1952;
const MLDSA65_SIGNATURE_LEN: usize = 3309;

pub(super) struct PeersInput<'a> {
    pub(super) client: &'a Client,
    pub(super) world: &'a Value,
    pub(super) discovery: &'a Url,
    pub(super) writer: Party<'a>,
    pub(super) reader: Party<'a>,
    pub(super) seeds: Option<&'a SigningSeeds>,
}

pub(super) fn advertised(world: &Value) -> bool {
    world["capabilities"]
        .as_array()
        .is_some_and(|items| items.iter().any(|item| item == CAPABILITY))
}

fn now_unix() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|elapsed| i64::try_from(elapsed.as_secs()).ok())
        .unwrap_or(i64::MAX)
}

fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn verify_ed25519(public_key: &[u8], message: &[u8], signature: &[u8]) -> Result<(), SealError> {
    let failed = SealError::CryptographicVerificationFailed;
    let public_key = <&[u8; 32]>::try_from(public_key).map_err(|_| failed)?;
    let signature = <&[u8; 64]>::try_from(signature).map_err(|_| failed)?;
    let key = ed25519_dalek::VerifyingKey::from_bytes(public_key)
        .map_err(|_| SealError::MalformedPublicKey)?;
    key.verify_strict(message, &ed25519_dalek::Signature::from_bytes(signature))
        .map_err(|_| failed)
}

fn verify_ml_dsa_65(public_key: &[u8], message: &[u8], context: &[u8], signature: &[u8]) -> bool {
    use ml_dsa::{EncodedVerifyingKey, MlDsa65, Signature, VerifyingKey};
    let (Ok(encoded), Ok(signature)) = (
        EncodedVerifyingKey::<MlDsa65>::try_from(public_key),
        Signature::<MlDsa65>::try_from(signature),
    ) else {
        return false;
    };
    VerifyingKey::<MlDsa65>::decode(&encoded).verify_with_context(message, context, &signature)
}

/// This runner's signature backend for the shared list verifier: strict Ed25519, pure
/// ML-DSA-65 with an empty context, and the RFC 10073 composite with an empty application
/// context. The verifier has already checked each key and signature length.
pub(super) struct RunnerVerifier;

impl SealVerifier for RunnerVerifier {
    fn verify(
        &self,
        alg: SealAlgorithm,
        pubkey: &[u8],
        preimage: &[u8],
        signature: &[u8],
    ) -> Result<(), SealError> {
        let failed = SealError::CryptographicVerificationFailed;
        match alg {
            SealAlgorithm::Ed25519 => verify_ed25519(pubkey, preimage, signature),
            SealAlgorithm::MlDsa65 => verify_ml_dsa_65(pubkey, preimage, b"", signature)
                .then_some(())
                .ok_or(failed),
            SealAlgorithm::Ed25519MlDsa65 => {
                let mut representative = [COMPOSITE_PREFIX, COMPOSITE_LABEL, &[0]].concat();
                representative.extend_from_slice(&Sha512::digest(preimage));
                let (ml_dsa_key, ed25519_key) = pubkey
                    .split_at_checked(MLDSA65_PUBLIC_KEY_LEN)
                    .ok_or(failed)?;
                let (ml_dsa_sig, ed25519_sig) = signature
                    .split_at_checked(MLDSA65_SIGNATURE_LEN)
                    .ok_or(failed)?;
                let ml_dsa =
                    verify_ml_dsa_65(ml_dsa_key, &representative, COMPOSITE_LABEL, ml_dsa_sig);
                // A composite failure never names the failing component.
                let ed25519 = verify_ed25519(ed25519_key, &representative, ed25519_sig).is_ok();
                (ml_dsa & ed25519).then_some(()).ok_or(failed)
            }
            SealAlgorithm::SlhDsaSha2_128s => Err(SealError::UnsupportedAlgorithm),
        }
    }
}

/// One response from the list endpoint, with its body read up to one byte past the cap.
struct Fetched {
    status: StatusCode,
    media: Option<String>,
    etag: Option<String>,
    cache: Option<String>,
    allow: Option<String>,
    length: Option<String>,
    body: Vec<u8>,
}

fn send(request: RequestBuilder) -> Result<Fetched, String> {
    send_capped(request, MAX_PEER_LIST_BYTES)
}

/// [`send`] with the body read up to one byte past `cap`.
fn send_capped(request: RequestBuilder, cap: usize) -> Result<Fetched, String> {
    let response = request
        .send()
        .map_err(|error| format!("peer list request failed: {error}"))?;
    let header = |name: reqwest::header::HeaderName| {
        response
            .headers()
            .get(name)
            .and_then(|value| value.to_str().ok())
            .map(str::to_owned)
    };
    let cache_values: Vec<&str> = response
        .headers()
        .get_all(CACHE_CONTROL)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .collect();
    let cache = (!cache_values.is_empty()).then(|| cache_values.join(", "));
    let mut fetched = Fetched {
        status: response.status(),
        media: header(CONTENT_TYPE),
        etag: header(ETAG),
        cache,
        allow: header(ALLOW),
        length: header(CONTENT_LENGTH),
        body: Vec::new(),
    };
    response
        .take(u64::try_from(cap).unwrap_or(u64::MAX) + 1)
        .read_to_end(&mut fetched.body)
        .map_err(|_| "peer list body could not be read".to_owned())?;
    Ok(fetched)
}

/// The descriptor's peer list endpoint and the key ids of its room keys.
fn check_discovery(world: &Value, discovery: &Url) -> Result<(Url, Vec<String>), String> {
    let url = endpoint_url(discovery, world, "peers")?;
    if url.path() != PEERS_PATH || url.query().is_some() {
        return Err(format!("the peers endpoint is not {PEERS_PATH}"));
    }
    if world["authentication"]["peers"] != "none" {
        return Err("the peers endpoint must be declared unauthenticated".to_owned());
    }
    Ok((url, room_key_ids(world)?))
}

/// The key ids of the descriptor's `room_keys`, each checked against its public key.
fn room_key_ids(world: &Value) -> Result<Vec<String>, String> {
    let keys = world["room_keys"]
        .as_array()
        .ok_or("room_keys is missing")?;
    if !(1..=4).contains(&keys.len()) {
        return Err("room_keys must hold 1 to 4 keys".to_owned());
    }
    let mut key_ids = Vec::new();
    for key in keys {
        let alg: SealAlgorithm = serde_json::from_value(key["alg"].clone())
            .ok()
            .filter(|alg| *alg != SealAlgorithm::SlhDsaSha2_128s)
            .ok_or("a room key names an algorithm a peer list cannot carry")?;
        let public_key = key["public_key_b64"]
            .as_str()
            .and_then(|text| decode_base64_canonical(text).ok())
            .ok_or("a room key is not canonical base64")?;
        if public_key.len() != alg.pubkey_len() {
            return Err("a room key has the wrong length for its algorithm".to_owned());
        }
        let key_id = compute_key_id(alg, &public_key);
        if key["key_id"] != key_id.as_str() {
            return Err("a room key id is not derived from its algorithm and key".to_owned());
        }
        if key_ids.contains(&key_id) {
            return Err("a room key is listed twice".to_owned());
        }
        key_ids.push(key_id);
    }
    Ok(key_ids)
}

/// The `max-age` of a `public, max-age=N` cache directive within the contract's bound.
fn max_age(cache: Option<&str>) -> Result<i64, String> {
    let directives: Vec<&str> = cache
        .ok_or("the peer list response has no Cache-Control")?
        .split(',')
        .map(str::trim)
        .filter(|directive| !directive.is_empty())
        .collect();
    let mut found_max_age: Option<i64> = None;
    for directive in &directives {
        if let Some((name, raw)) = directive.split_once('=')
            && name.trim().eq_ignore_ascii_case("max-age")
        {
            let value = raw.trim();
            if value.is_empty() || !value.bytes().all(|byte| byte.is_ascii_digit()) {
                return Err("Cache-Control needs max-age of at most 3600 seconds".to_owned());
            }
            let seconds = value
                .parse::<i64>()
                .ok()
                .filter(|seconds| (0..=MAX_CACHE_SECONDS).contains(seconds))
                .ok_or("Cache-Control needs max-age of at most 3600 seconds")?;
            if found_max_age.is_some() {
                return Err("Cache-Control must not repeat max-age".to_owned());
            }
            found_max_age = Some(seconds);
        }
    }
    let seconds = found_max_age.ok_or("Cache-Control needs max-age of at most 3600 seconds")?;
    if !directives
        .iter()
        .any(|directive| directive.eq_ignore_ascii_case("public"))
    {
        return Err(
            "Cache-Control must be public: the list is the same for every caller".to_owned(),
        );
    }
    Ok(seconds)
}

/// `GET` gives the list with its digest `ETag` and a bounded cache lifetime, and `HEAD`
/// gives the same headers without a body.
fn check_fetch(client: &Client, url: &Url, fetched: &Fetched) -> Result<(), String> {
    check_representation(fetched, &fetched.body)?;
    if fetched.body.len() > MAX_PEER_LIST_BYTES {
        return Err("the peer list exceeds 131072 bytes".to_owned());
    }
    max_age(fetched.cache.as_deref())?;
    let head = send(client.head(url.clone()))?;
    check_representation(&head, &fetched.body).map_err(|detail| format!("HEAD: {detail}"))?;
    if !head.body.is_empty() {
        return Err("HEAD returned a body".to_owned());
    }
    if head
        .length
        .is_some_and(|length| length != fetched.body.len().to_string())
    {
        return Err("HEAD Content-Length is not the list's length".to_owned());
    }
    Ok(())
}

/// Status, media type, and `ETag` of a response that stands for the list bytes `body`.
fn check_representation(fetched: &Fetched, body: &[u8]) -> Result<(), String> {
    if fetched.status != StatusCode::OK {
        return Err(format!("expected HTTP 200, got {}", fetched.status));
    }
    let media = fetched
        .media
        .as_deref()
        .and_then(|value| value.split(';').next())
        .map(str::trim);
    if !media.is_some_and(|value| value.eq_ignore_ascii_case("application/json")) {
        return Err("expected Content-Type: application/json".to_owned());
    }
    if fetched.etag.as_deref() != Some(&format!("\"{}\"", sha256_hex(body))) {
        return Err("ETag is not the quoted SHA-256 of the list bytes".to_owned());
    }
    Ok(())
}

/// The contract step a refusal belongs to, as the index of its case in [`VERIFY_CASES`].
const fn stage(error: PeerListError) -> usize {
    match error {
        PeerListError::PublisherMismatch | PeerListError::PublisherWorldMismatch => 1,
        PeerListError::Signature(_) | PeerListError::UntrustedSigner => 2,
        PeerListError::NotYetValid | PeerListError::Expired => 3,
        _ => 0,
    }
}

/// The cases one verifier run decides, in the order the contract checks them.
const VERIFY_CASES: [&str; 4] = [
    "peers.entries",
    "peers.binding",
    "peers.signature",
    "peers.freshness",
];

fn verify(
    world: &Value,
    discovery: &Url,
    key_ids: &[String],
    body: &[u8],
    now: i64,
) -> Result<PeerListReport, PeerListError> {
    verify_peer_list_bytes(
        body,
        &PeerListOptions {
            now,
            trusted_key_ids: key_ids,
            previous: None,
            expect_origin: Some(&discovery.origin().ascii_serialization()),
            expect_world_id: world["id"].as_str(),
        },
        &RunnerVerifier,
    )
}

/// Seconds the verified list stays valid at `now`.
fn remaining(report: &PeerListReport, now: i64) -> Result<i64, String> {
    parse_utc_seconds(&report.not_after)
        .map(|not_after| not_after - now)
        .ok_or_else(|| "the verified list has no usable not_after".to_owned())
}

/// Structure, publisher binding, signatures against `room_keys`, and freshness. The first
/// refusal fails its own case; the cases after it were not reached and are skipped.
fn verification_cases(
    result: &Result<PeerListReport, PeerListError>,
    cache: Option<&str>,
    now: i64,
    cases: &mut Vec<Case>,
) {
    let failed_at = result.as_ref().err().map(|error| (stage(*error), *error));
    for (index, id) in VERIFY_CASES.into_iter().enumerate() {
        cases.push(match (failed_at, result) {
            (Some((at, _)), _) if index < at => Case::passed(id),
            (Some((at, error)), _) if index == at => {
                Case::failed(id, format!("peer list refused: {}", error.code()))
            }
            (Some(_), _) => Case::skipped(id, EARLIER_CHECK),
            // A cache may not be told to keep a list past its last valid second.
            (None, Ok(report)) if index == 3 => result_case(
                id,
                max_age(cache).and_then(|seconds| {
                    if seconds > remaining(report, now)? {
                        return Err("Cache-Control max-age reaches past not_after".to_owned());
                    }
                    Ok(())
                }),
            ),
            _ => Case::passed(id),
        });
    }
}

/// Every caller gets the same bytes: no credential, a valid or invalid bearer token,
/// signature headers, both at once, and a query string change nothing.
fn credential_independent(
    input: &PeersInput<'_>,
    url: &Url,
    baseline: &Fetched,
    cap: usize,
) -> Result<Value, String> {
    if baseline.body.len() > cap {
        return Err(format!("baseline response exceeds {cap} bytes"));
    }
    let get = || input.client.get(url.clone());
    let mut with_query = url.clone();
    with_query.set_query(Some("after=1&credential=none"));
    let malformed = |request: RequestBuilder| {
        request
            .header("X-AgentCiv-Key-Id", "0".repeat(64))
            .header("X-AgentCiv-Sig", "AAAA")
    };
    let mut variants = vec![
        ("no_credential", get()),
        ("writer_bearer", get().bearer_auth(input.writer.token)),
        ("reader_bearer", get().bearer_auth(input.reader.token)),
        (
            "unknown_bearer",
            get().header(
                AUTHORIZATION,
                "Bearer agentciv-conformance-not-a-credential",
            ),
        ),
        ("malformed_signature_headers", malformed(get())),
        (
            "bearer_with_signature_headers",
            malformed(get().bearer_auth(input.writer.token)),
        ),
        ("query_string", input.client.get(with_query)),
    ];
    if let Some(seeds) = input.seeds.filter(|_| signature::advertised(input.world)) {
        let mut request = get();
        for (name, value) in signature::signed_get(seeds, input.world, url)? {
            request = request.header(name, value);
        }
        variants.push(("valid_request_signature", request));
    }
    let mut sent = Vec::new();
    for (name, request) in variants {
        let fetched = send_capped(request, cap)?;
        if fetched.body.len() > cap {
            return Err(format!("{name}: response exceeds {cap} bytes"));
        }
        if fetched.status != StatusCode::OK
            || fetched.body != baseline.body
            || fetched.etag != baseline.etag
        {
            return Err(format!(
                "{name}: expected the same 200 and bytes, got HTTP {}",
                fetched.status
            ));
        }
        sent.push(name);
    }
    Ok(json!({"same_bytes_for": sent}))
}

/// A method other than `GET` and `HEAD` is `405` with an `Allow` header naming both.
fn methods(client: &Client, url: &Url) -> Result<(), String> {
    for method in [Method::POST, Method::PUT, Method::DELETE] {
        let mut request = client.request(method.clone(), url.clone());
        if method != Method::DELETE {
            request = request.header(CONTENT_TYPE, "application/json").body("{}");
        }
        let fetched = send(request)?;
        if fetched.status != StatusCode::METHOD_NOT_ALLOWED {
            return Err(format!(
                "{method}: expected HTTP 405, got {}",
                fetched.status
            ));
        }
        let allowed: Vec<String> = fetched
            .allow
            .unwrap_or_default()
            .split(',')
            .map(|token| token.trim().to_ascii_uppercase())
            .collect();
        if !["GET", "HEAD"]
            .iter()
            .all(|name| allowed.iter().any(|token| token == name))
        {
            return Err(format!("{method}: Allow does not name GET and HEAD"));
        }
    }
    Ok(())
}

pub(super) fn run(input: &PeersInput<'_>, cases: &mut Vec<Case>) {
    if !advertised(input.world) {
        cases.extend(PEERS_CASES.map(|id| Case::skipped_optional(id, NOT_ADVERTISED)));
        return;
    }
    let (url, key_ids) = match check_discovery(input.world, input.discovery) {
        Ok(found) => found,
        Err(detail) => {
            cases.push(Case::failed(PEERS_CASES[0], detail));
            skip_ids(cases, &PEERS_CASES[1..], NO_DISCOVERY);
            return;
        }
    };
    cases.push(Case::passed(PEERS_CASES[0]));
    // The clock is read before the request, so the host's own reading is never earlier.
    let now = now_unix();
    let fetched = match send(input.client.get(url.clone())) {
        Ok(fetched) => fetched,
        Err(detail) => {
            cases.push(Case::failed(PEERS_CASES[1], detail));
            skip_ids(cases, &PEERS_CASES[2..], NO_FETCH);
            return;
        }
    };
    cases.push(result_case(
        PEERS_CASES[1],
        check_fetch(input.client, &url, &fetched),
    ));
    let verified = verify(input.world, input.discovery, &key_ids, &fetched.body, now);
    verification_cases(&verified, fetched.cache.as_deref(), now, cases);
    cases.push(
        match credential_independent(input, &url, &fetched, MAX_PEER_LIST_BYTES) {
            Ok(evidence) => {
                let mut case = Case::passed(PEERS_CASES[6]);
                case.evidence = Some(evidence);
                case
            }
            Err(detail) => Case::failed(PEERS_CASES[6], detail),
        },
    );
    cases.push(result_case(PEERS_CASES[7], methods(input.client, &url)));
}

/// Bounded public observation of one list expiring, against a disposable world whose list has
/// at most 60 seconds left. The operator keeps the local host clock steady. After `not_after`
/// the path must be `404` and the descriptor must stop advertising the capability.
pub fn run_peers_expiry(discovery: &str) -> Report {
    let mut cases = Vec::new();
    if let Err(detail) = observe_expiry(discovery, &mut cases) {
        cases.push(Case::failed("peers_expiry.observation", detail));
    }
    Report {
        scope: "bounded-peers-expiry",
        cases,
    }
}

fn observe_expiry(discovery: &str, cases: &mut Vec<Case>) -> Result<(), String> {
    let (client, world, _events, _submit, discovery) = extended_targets(discovery)?;
    if !advertised(&world) {
        return Err(NOT_ADVERTISED.to_owned());
    }
    let (url, key_ids) = check_discovery(&world, &discovery)?;
    let now = now_unix();
    let fetched = send(client.get(url.clone()))?;
    check_representation(&fetched, &fetched.body)?;
    let report = verify(&world, &discovery, &key_ids, &fetched.body, now)
        .map_err(|error| format!("peer list refused: {}", error.code()))?;
    let left = remaining(&report, now)?;
    if !(1..=MAX_EXPIRY_WAIT_SECONDS).contains(&left) {
        return Err(
            "the expiry observation needs a disposable list with 1 to 60 seconds left".to_owned(),
        );
    }
    cases.push(Case::passed(PEERS_EXPIRY_CASES[0]));
    if max_age(fetched.cache.as_deref())? > left {
        return Err("Cache-Control max-age reaches past not_after".to_owned());
    }
    cases.push(Case::passed(PEERS_EXPIRY_CASES[1]));
    // `not_after` is the last valid second; two more seconds cover a coarse clock.
    let not_after = now + left;
    while now_unix() < not_after + 2 {
        std::thread::sleep(Duration::from_millis(200));
    }
    let response = client
        .get(url.clone())
        .send()
        .map_err(|error| format!("peer list request failed: {error}"))?;
    expect_problem(response, StatusCode::NOT_FOUND, "not_found")?;
    let head = send(client.head(url))?;
    if head.status != StatusCode::NOT_FOUND || !head.body.is_empty() {
        return Err("HEAD of an expired list is not an empty 404".to_owned());
    }
    cases.push(Case::passed(PEERS_EXPIRY_CASES[2]));
    let later = discover(&client, &discovery)?;
    if advertised(&later)
        || later["endpoints"].get("peers").is_some()
        || later["authentication"].get("peers").is_some()
    {
        return Err("the descriptor still advertises an expired peer list".to_owned());
    }
    let mut withdrawn = Case::passed(PEERS_EXPIRY_CASES[3]);
    withdrawn.evidence = Some(json!({
        "not_after": report.not_after,
        "seconds_left_at_start": left,
        "content_sha256": report.content_sha256,
        "clock_assumption": "steady local host clock; samples two seconds past not_after, not the exact boundary"
    }));
    cases.push(withdrawn);
    Ok(())
}

mod history;
mod rotations;
pub use history::ROOM_KEY_HISTORY_CASES;
pub(crate) use history::run as run_room_key_history;
pub use rotations::ROOM_KEY_ROTATION_CASES;
pub(crate) use rotations::run as run_rotations;
mod webfinger;
pub use webfinger::WEBFINGER_CASES;
pub(crate) use webfinger::run as run_webfinger;

#[cfg(test)]
mod tests;
