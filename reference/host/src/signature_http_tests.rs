//! Signed requests over public HTTP against the loopback host.

use std::time::{SystemTime, UNIX_EPOCH};

use ed25519_dalek::Signer;
use reqwest::blocking::{Client, RequestBuilder};
use serde_json::{Value, json};
use tempfile::tempdir;

use agentciv_archive::request_signing::{UnsignedRequest, sign_request_with};
use agentciv_conformance::{
    CaseStatus, EXPIRED_NOT_AFTER, SIGNATURE_CASES, SigningSeeds, run_extended_signed,
};

use crate::signature::{
    COMPOSITE_LABEL, RegisteredKey, SignatureAlg, b64_encode, composite_message_representative,
    key_id,
};
use crate::store::Store;
use crate::tests::{body_json, client, config};
use crate::{HostConfig, Visibility, checked_config, load_config, start_host, start_test_host};

const ED_SEED: [u8; 32] = [7; 32];
const ML_SEED: [u8; 32] = [9; 32];
const WORLD: &str = "civ:local";

struct TestKey {
    alg: SignatureAlg,
    seed: [u8; 32],
}

fn ml_dsa_key(seed: [u8; 32]) -> ml_dsa::SigningKey<ml_dsa::MlDsa65> {
    use ml_dsa::{MlDsa65, Seed, SigningKey};
    SigningKey::<MlDsa65>::from_seed(&Seed::from(seed))
}

impl TestKey {
    /// For a composite key, the Ed25519 secret derived from the ML-DSA-65 seed.
    fn second(&self) -> [u8; 32] {
        self.seed.map(|byte| byte ^ 0x5a)
    }

    fn public_key(&self) -> Vec<u8> {
        match self.alg {
            SignatureAlg::Ed25519 => ed25519_dalek::SigningKey::from_bytes(&self.seed)
                .verifying_key()
                .to_bytes()
                .to_vec(),
            SignatureAlg::MlDsa65 => ml_dsa_key(self.seed)
                .expanded_key()
                .verifying_key()
                .encode()
                .to_vec(),
            SignatureAlg::Ed25519MlDsa65 => {
                let mut key = ml_dsa_key(self.seed)
                    .expanded_key()
                    .verifying_key()
                    .encode()
                    .to_vec();
                key.extend_from_slice(
                    &ed25519_dalek::SigningKey::from_bytes(&self.second())
                        .verifying_key()
                        .to_bytes(),
                );
                key
            }
        }
    }

    fn sign(&self, message: &[u8]) -> Vec<u8> {
        match self.alg {
            SignatureAlg::Ed25519 => ed25519_dalek::SigningKey::from_bytes(&self.seed)
                .sign(message)
                .to_bytes()
                .to_vec(),
            SignatureAlg::MlDsa65 => ml_dsa_key(self.seed)
                .expanded_key()
                .sign_deterministic(message, b"")
                .expect("ML-DSA-65 signature")
                .encode()
                .to_vec(),
            SignatureAlg::Ed25519MlDsa65 => {
                let representative =
                    composite_message_representative(message, b"").expect("representative");
                let mut signature = ml_dsa_key(self.seed)
                    .expanded_key()
                    .sign_deterministic(&representative, COMPOSITE_LABEL)
                    .expect("ML-DSA-65 signature")
                    .encode()
                    .to_vec();
                signature.extend_from_slice(
                    &ed25519_dalek::SigningKey::from_bytes(&self.second())
                        .sign(&representative)
                        .to_bytes(),
                );
                signature
            }
        }
    }

    fn registered(&self, principal: &str) -> RegisteredKey {
        RegisteredKey {
            principal: principal.to_owned(),
            alg: self.alg,
            public_key: self.public_key(),
            not_after: None,
        }
    }
}

const ED: TestKey = TestKey {
    alg: SignatureAlg::Ed25519,
    seed: ED_SEED,
};
const ML: TestKey = TestKey {
    alg: SignatureAlg::MlDsa65,
    seed: ML_SEED,
};
const HYBRID: TestKey = TestKey {
    alg: SignatureAlg::Ed25519MlDsa65,
    seed: [11; 32],
};
const STRANGER: TestKey = TestKey {
    alg: SignatureAlg::Ed25519,
    seed: [3; 32],
};

fn now() -> i64 {
    i64::try_from(
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_secs(),
    )
    .expect("time")
}

struct Signing<'a> {
    key: &'a TestKey,
    method: &'a str,
    origin: &'a str,
    world: &'a str,
    target: &'a str,
    body: &'a [u8],
    ts: i64,
    nonce: String,
    key_id: Option<String>,
}

impl<'a> Signing<'a> {
    fn new(
        key: &'a TestKey,
        method: &'a str,
        origin: &'a str,
        target: &'a str,
        body: &'a [u8],
    ) -> Self {
        Self {
            key,
            method,
            origin,
            world: WORLD,
            target,
            body,
            ts: now(),
            nonce: fresh_nonce(),
            key_id: None,
        }
    }

    /// Sign through the shared client helper in `agentciv_archive::request_signing`, the
    /// same signature base the `agentciv-archive sign-request` command uses.
    fn headers(&self) -> Vec<(&'static str, String)> {
        let alg = agentciv_archive::issue::parse_algorithm(self.key.alg.as_str()).expect("alg");
        let key_id = self
            .key_id
            .clone()
            .unwrap_or_else(|| key_id(self.key.alg, &self.key.public_key()));
        let request = UnsignedRequest {
            method: self.method,
            origin: self.origin,
            world: self.world,
            target: self.target,
            body: self.body,
        };
        let (headers, _) = sign_request_with(&request, alg, &key_id, self.ts, &self.nonce, |m| {
            Ok(self.key.sign(m))
        })
        .expect("signed by the client helper");
        headers
            .pairs()
            .into_iter()
            .map(|(name, value)| (name, value.to_owned()))
            .collect()
    }
}

fn fresh_nonce() -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(1);
    let value = COUNTER.fetch_add(1, Ordering::Relaxed);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock")
        .subsec_nanos();
    format!("{:016x}{:08x}{:08x}", value, nanos, std::process::id())
}

fn with_headers(mut request: RequestBuilder, headers: &[(&'static str, String)]) -> RequestBuilder {
    for (name, value) in headers {
        request = request.header(*name, value);
    }
    request
}

fn message(id: &str, from: &str, text: &str) -> Vec<u8> {
    serde_json::to_vec(&json!({
        "protocol_version": "0.1-draft",
        "type": "message",
        "id": id,
        "world": WORLD,
        "from": from,
        "to": ["agent:reader"],
        "body": {"text": text}
    }))
    .expect("message")
}

fn signed_config(dir: &std::path::Path) -> HostConfig {
    let mut host = config(dir, Visibility::Members);
    host.signing_keys = vec![
        ED.registered("agent:abc123"),
        ML.registered("agent:reader"),
        HYBRID.registered("agent:abc123"),
    ];
    host
}

fn post(
    http: &Client,
    url: &str,
    headers: &[(&'static str, String)],
    body: &[u8],
) -> (u16, Option<String>, Value) {
    let response = with_headers(http.post(url), headers)
        .header("Content-Type", "application/json")
        .body(body.to_vec())
        .send()
        .expect("send");
    let status = response.status().as_u16();
    let challenge = response
        .headers()
        .get("www-authenticate")
        .map(|value| value.to_str().expect("ascii").to_owned());
    (status, challenge, body_json(response))
}

fn get(http: &Client, url: &str, headers: &[(&'static str, String)]) -> (u16, Value) {
    let response = with_headers(http.get(url), headers).send().expect("send");
    let status = response.status().as_u16();
    (status, body_json(response))
}

fn exercise(discovery: &str) {
    let http = client();
    let descriptor: Value = body_json(http.get(discovery).send().expect("discover"));
    let origin = descriptor["authentication"]["signature"]["canonical_origin"]
        .as_str()
        .expect("canonical origin")
        .to_owned();
    assert!(
        descriptor["capabilities"]
            .as_array()
            .expect("capabilities")
            .contains(&json!("auth.signature"))
    );
    assert_eq!(
        descriptor["authentication"]["signature"],
        json!({
            "preimage": "agentciv-commons-req-v1",
            "algorithms": ["ed25519", "ed25519+ml-dsa-65", "ml-dsa-65"],
            "canonical_origin": origin,
            "clock_skew_seconds": 300,
            "nonce_ttl_seconds": 600
        })
    );
    assert_eq!(descriptor["authentication"]["submit"], "bearer");
    let schema: Value =
        serde_json::from_str(include_str!("../../../schemas/world.schema.json")).expect("schema");
    assert!(
        jsonschema::validator_for(&schema)
            .expect("compile")
            .is_valid(&descriptor)
    );
    let submit = format!("{origin}/submit");
    let collaborate = format!("{origin}/collaborate");

    // Ed25519 submission, then the same headers again, then a fresh signature over the same bytes.
    let first = message("msg:signed-1", "agent:abc123", "signed hello");
    let signing = Signing::new(&ED, "POST", &origin, "/submit", &first);
    let headers = signing.headers();
    let (status, _, receipt) = post(&http, &submit, &headers, &first);
    assert_eq!(status, 200, "{receipt}");
    let (status, challenge, problem) = post(&http, &submit, &headers, &first);
    assert_eq!(
        (status, problem["code"].as_str()),
        (401, Some("authentication_required"))
    );
    assert_eq!(
        challenge.as_deref(),
        Some("Bearer realm=\"agentciv\", AgentCiv-Sig realm=\"agentciv\"")
    );
    let retry = Signing::new(&ED, "POST", &origin, "/submit", &first).headers();
    let (status, _, again) = post(&http, &submit, &retry, &first);
    assert_eq!((status, &again), (200, &receipt));

    // An RFC 10073 composite submission; a 4,500-character signature header fits.
    let hybrid_body = message("msg:hybrid-1", "agent:abc123", "hybrid hello");
    let hybrid = Signing::new(&HYBRID, "POST", &origin, "/submit", &hybrid_body).headers();
    assert_eq!(hybrid[4].1.len(), 4500);
    let (status, _, hybrid_receipt) = post(&http, &submit, &hybrid, &hybrid_body);
    assert_eq!(status, 200, "{hybrid_receipt}");
    // One valid component is not enough, and neither is a stripped component.
    let mut broken = Signing::new(&HYBRID, "POST", &origin, "/submit", &hybrid_body).headers();
    let mut raw = crate::signature::canonical_b64decode(&broken[4].1).expect("signature");
    raw[3309] ^= 1;
    broken[4].1 = b64_encode(&raw);
    let (status, challenge, problem) = post(&http, &submit, &broken, &hybrid_body);
    assert_eq!(
        (status, problem["code"].as_str()),
        (401, Some("authentication_required"))
    );
    assert!(challenge.expect("challenge").contains("AgentCiv-Sig"));
    let mut stripped = Signing::new(&HYBRID, "POST", &origin, "/submit", &hybrid_body).headers();
    let raw = crate::signature::canonical_b64decode(&stripped[4].1).expect("signature");
    stripped[1].1 = "ml-dsa-65".to_owned();
    stripped[4].1 = b64_encode(&raw[..3309]);
    let (status, _, _) = post(&http, &submit, &stripped, &hybrid_body);
    assert_eq!(status, 401);

    // Bearer stays first-class on the same world.
    let bearer = message("msg:bearer-1", "agent:abc123", "bearer hello");
    let (status, _, _) = post(
        &http,
        &submit,
        &[("Authorization", "Bearer token-writer".to_owned())],
        &bearer,
    );
    assert_eq!(status, 200);

    // ML-DSA-65 signed read with a query, bound to the read-only principal.
    let target = "/events";
    let read = Signing::new(&ML, "GET", &origin, target, b"").headers();
    let (status, page) = get(&http, &format!("{origin}{target}"), &read);
    assert_eq!(status, 200, "{page}");
    assert_eq!(page["events"].as_array().expect("events").len(), 3);
    let cursor = page["next_cursor"].as_str().expect("cursor").to_owned();
    let query_target = format!("/events?after={cursor}");
    let paged = Signing::new(&ML, "GET", &origin, &query_target, b"").headers();
    let (status, _) = get(&http, &format!("{origin}{query_target}"), &paged);
    assert_eq!(status, 200);
    let tampered = Signing::new(&ML, "GET", &origin, &query_target, b"").headers();
    let (status, problem) = get(&http, &format!("{origin}/events?after=other"), &tampered);
    assert_eq!(
        (status, problem["code"].as_str()),
        (401, Some("authentication_required"))
    );

    // A verified signature from a read-only key reaches the grant check, and its nonce is spent.
    let denied_body = message("msg:reader-1", "agent:reader", "not allowed");
    let denied = Signing::new(&ML, "POST", &origin, "/submit", &denied_body).headers();
    let (status, _, problem) = post(&http, &submit, &denied, &denied_body);
    assert_eq!((status, problem["code"].as_str()), (403, Some("forbidden")));
    let (status, _, _) = post(&http, &submit, &denied, &denied_body);
    assert_eq!(status, 401);

    // Uniform 401 for every verification failure.
    let body = message("msg:signed-2", "agent:abc123", "two");
    let mut wrong_world = Signing::new(&ED, "POST", &origin, "/submit", &body);
    wrong_world.world = "civ:elsewhere";
    let mut stale = Signing::new(&ED, "POST", &origin, "/submit", &body);
    stale.ts -= 900;
    let mut confused = Signing::new(&ML, "POST", &origin, "/submit", &body);
    confused.key_id = Some(key_id(SignatureAlg::Ed25519, &ED.public_key()));
    let tampered_body = message("msg:signed-2", "agent:abc123", "changed");
    let cases = [
        (wrong_world.headers(), body.clone(), submit.clone()),
        (stale.headers(), body.clone(), submit.clone()),
        (confused.headers(), body.clone(), submit.clone()),
        (
            Signing::new(&STRANGER, "POST", &origin, "/submit", &body).headers(),
            body.clone(),
            submit.clone(),
        ),
        (
            Signing::new(&ED, "POST", &origin, "/submit", &body).headers(),
            tampered_body,
            submit.clone(),
        ),
        (
            Signing::new(&ED, "POST", &origin, "/submit", &body).headers(),
            body.clone(),
            collaborate.clone(),
        ),
    ];
    for (headers, sent, url) in cases {
        let (status, challenge, problem) = post(&http, &url, &headers, &sent);
        assert_eq!(status, 401, "{url} {problem}");
        assert_eq!(problem["code"], "authentication_required");
        assert!(challenge.expect("challenge").contains("AgentCiv-Sig"));
    }

    // Header-level refusals.
    let mut both = Signing::new(&ED, "POST", &origin, "/submit", &body).headers();
    both.push(("Authorization", "Bearer token-writer".to_owned()));
    let (status, _, problem) = post(&http, &submit, &both, &body);
    assert_eq!(
        (status, problem["code"].as_str()),
        (400, Some("ambiguous_credentials"))
    );
    let mut missing = Signing::new(&ED, "POST", &origin, "/submit", &body).headers();
    missing.retain(|(name, _)| *name != "X-AgentCiv-Nonce");
    let (status, _, problem) = post(&http, &submit, &missing, &body);
    assert_eq!(
        (status, problem["code"].as_str()),
        (400, Some("invalid_signature_headers"))
    );

    // A signed body over the published limit is refused without verification.
    let oversized = vec![b' '; 2048];
    let large = Signing::new(&ED, "POST", &origin, "/submit", &oversized).headers();
    let (status, _, problem) = post(&http, &submit, &large, &oversized);
    assert_eq!(
        (status, problem["code"].as_str()),
        (413, Some("payload_too_large"))
    );

    // A signed collaboration record and a signed checkpoint read.
    let revision = serde_json::to_vec(&json!({
        "protocol_version": "0.1-draft",
        "type": "artifact_revision",
        "id": "rev:signed-1",
        "world": WORLD,
        "from": "agent:abc123",
        "artifact_id": "artifact:signed",
        "to": ["agent:reader"],
        "media_type": "text/plain",
        "body": {"text": "signed draft"}
    }))
    .expect("revision");
    let signed = Signing::new(&ED, "POST", &origin, "/collaborate", &revision).headers();
    let (status, _, receipt) = post(&http, &collaborate, &signed, &revision);
    assert_eq!(status, 200, "{receipt}");
    let checkpoint = Signing::new(&ML, "GET", &origin, "/checkpoint", b"").headers();
    let (status, body) = get(&http, &format!("{origin}/checkpoint"), &checkpoint);
    assert_eq!(status, 200, "{body}");
    let changes = Signing::new(&ML, "GET", &origin, "/changes", b"").headers();
    let (status, body) = get(&http, &format!("{origin}/changes"), &changes);
    assert_eq!(status, 200, "{body}");
    let (status, problem) = get(&http, &format!("{origin}/changes"), &changes);
    assert_eq!(
        (status, problem["code"].as_str()),
        (401, Some("authentication_required"))
    );
}

#[tokio::test]
async fn signed_requests_authenticate_alongside_bearer_tokens() {
    let dir = tempdir().expect("temp");
    let host = start_test_host(signed_config(dir.path()))
        .await
        .expect("host");
    let discovery = host.discovery.clone();
    tokio::task::spawn_blocking(move || exercise(&discovery))
        .await
        .expect("exercise");
}

/// A forced self-test failure for one algorithm withholds it from discovery and
/// refuses its requests with the same `401` as an unknown key, while the other
/// algorithms keep working. Discovery says nothing else about the failure.
#[tokio::test]
async fn a_failed_self_test_withholds_one_algorithm() {
    let dir = tempdir().expect("temp");
    let host = start_host(
        signed_config(dir.path()),
        &[SignatureAlg::Ed25519],
        crate::peers::system_clock(),
    )
    .await
    .expect("host");
    let discovery = host.discovery.clone();
    tokio::task::spawn_blocking(move || {
        let http = client();
        let descriptor: Value = body_json(http.get(&discovery).send().expect("discover"));
        let origin = discovery
            .trim_end_matches("/.well-known/agentciv")
            .to_owned();
        assert_eq!(
            descriptor["authentication"]["signature"],
            json!({
                "preimage": "agentciv-commons-req-v1",
                "algorithms": ["ed25519+ml-dsa-65", "ml-dsa-65"],
                "canonical_origin": origin,
                "clock_skew_seconds": 300,
                "nonce_ttl_seconds": 600
            })
        );
        let submit = format!("{origin}/submit");
        let body = message("msg:self-test-1", "agent:abc123", "hello");
        let withheld = Signing::new(&ED, "POST", &origin, "/submit", &body).headers();
        let (status, challenge, refused) = post(&http, &submit, &withheld, &body);
        assert_eq!(status, 401, "{refused}");
        let unknown = Signing::new(&STRANGER, "POST", &origin, "/submit", &body).headers();
        let (unknown_status, unknown_challenge, unknown_body) =
            post(&http, &submit, &unknown, &body);
        assert_eq!(
            (status, challenge, refused),
            (unknown_status, unknown_challenge, unknown_body)
        );
        let hybrid = Signing::new(&HYBRID, "POST", &origin, "/submit", &body).headers();
        let (status, _, receipt) = post(&http, &submit, &hybrid, &body);
        assert_eq!(status, 200, "{receipt}");
    })
    .await
    .expect("exercise");
}

/// When every algorithm fails its self-test, the host serves as if no key were
/// registered: no `auth.signature`, a bearer-only challenge, bearer still works.
#[tokio::test]
async fn a_host_whose_self_tests_all_fail_offers_bearer_only() {
    let dir = tempdir().expect("temp");
    let host = start_host(
        signed_config(dir.path()),
        &SignatureAlg::ALL,
        crate::peers::system_clock(),
    )
    .await
    .expect("host");
    let discovery = host.discovery.clone();
    tokio::task::spawn_blocking(move || {
        let http = client();
        let descriptor: Value = body_json(http.get(&discovery).send().expect("discover"));
        assert!(
            !descriptor["capabilities"]
                .as_array()
                .expect("capabilities")
                .contains(&json!("auth.signature"))
        );
        assert!(descriptor["authentication"].get("signature").is_none());
        let origin = discovery
            .trim_end_matches("/.well-known/agentciv")
            .to_owned();
        let submit = format!("{origin}/submit");
        let body = message("msg:self-test-2", "agent:abc123", "hello");
        for key in [&ED, &ML, &HYBRID] {
            let headers = Signing::new(key, "POST", &origin, "/submit", &body).headers();
            let (status, challenge, problem) = post(&http, &submit, &headers, &body);
            assert_eq!(
                (status, problem["code"].as_str()),
                (401, Some("authentication_required"))
            );
            assert_eq!(challenge.as_deref(), Some("Bearer realm=\"agentciv\""));
        }
        let (status, _, _) = post(
            &http,
            &submit,
            &[("Authorization", "Bearer token-writer".to_owned())],
            &body,
        );
        assert_eq!(status, 200);
    })
    .await
    .expect("exercise");
}

#[tokio::test]
async fn a_host_without_keys_does_not_advertise_or_accept_signatures() {
    let dir = tempdir().expect("temp");
    let host = start_test_host(config(dir.path(), Visibility::Members))
        .await
        .expect("host");
    let discovery = host.discovery.clone();
    tokio::task::spawn_blocking(move || {
        let http = client();
        let descriptor: Value = body_json(http.get(&discovery).send().expect("discover"));
        assert!(
            !descriptor["capabilities"]
                .as_array()
                .expect("capabilities")
                .contains(&json!("auth.signature"))
        );
        assert!(descriptor["authentication"].get("signature").is_none());
        let origin = discovery
            .trim_end_matches("/.well-known/agentciv")
            .to_owned();
        let body = message("msg:unsigned", "agent:abc123", "hello");
        let headers = Signing::new(&ED, "POST", &origin, "/submit", &body).headers();
        let (status, challenge, _) = post(&http, &format!("{origin}/submit"), &headers, &body);
        assert_eq!(status, 401);
        assert_eq!(challenge.as_deref(), Some("Bearer realm=\"agentciv\""));
    })
    .await
    .expect("exercise");
}

#[test]
fn nonce_memory_refuses_reuse_until_expiry() {
    let dir = tempdir().expect("temp");
    let host = config(dir.path(), Visibility::Members);
    let store = Store::open(
        &host.database_path,
        &host.world_id,
        host.visibility,
        host.retention_seconds,
        &[("agent:abc123".to_owned(), true, true)],
    )
    .expect("store");
    assert!(
        store
            .consume_signature_nonce("k", "n", 1600, 1000)
            .expect("first")
    );
    assert!(
        !store
            .consume_signature_nonce("k", "n", 1600, 1000)
            .expect("replay")
    );
    assert!(
        store
            .consume_signature_nonce("other", "n", 1600, 1000)
            .expect("other key")
    );
    assert_eq!(store.signature_nonce_count().expect("count"), 2);
    // The timestamp window includes its last second, even when TTL equals skew.
    assert!(
        !store
            .consume_signature_nonce("k", "n", 2300, 1600)
            .expect("last retained second")
    );
    assert_eq!(store.signature_nonce_count().expect("count"), 2);
    assert!(
        store
            .consume_signature_nonce("k", "n", 2300, 1601)
            .expect("expired")
    );
    assert_eq!(store.signature_nonce_count().expect("count"), 1);
}

#[test]
fn signing_key_configuration_is_checked() {
    let dir = tempdir().expect("temp");
    assert!(checked_config(signed_config(dir.path())).is_ok());

    let mut host = signed_config(dir.path());
    host.signing_keys[0].principal = "agent:nobody".to_owned();
    assert!(checked_config(host).is_err());

    let mut host = signed_config(dir.path());
    host.signing_keys.push(ED.registered("agent:reader"));
    assert!(checked_config(host).is_err());

    let mut host = signed_config(dir.path());
    host.signing_keys[0].public_key.pop();
    assert!(checked_config(host).is_err());

    let mut host = signed_config(dir.path());
    host.world_id = "civ:two\nlines".to_owned();
    assert!(checked_config(host).is_err());
}

#[test]
fn configuration_file_registers_public_keys() {
    let dir = tempdir().expect("temp");
    let path = dir.path().join("host.json");
    let write = |keys: Value| {
        let file = json!({
            "world_id": WORLD,
            "title": "Local",
            "database_path": "world.sqlite",
            "listen": "127.0.0.1:0",
            "visibility": "members",
            "retention_seconds": 60,
            "max_payload_bytes": 1024,
            "credentials": [
                {"principal": "agent:abc123", "token": "token-writer", "read": true, "write": true,
                 "public_keys": keys}
            ]
        });
        std::fs::write(&path, serde_json::to_vec(&file).expect("json")).expect("write");
    };
    write(json!([{"alg": "ed25519", "public_key_b64": b64_encode(&ED.public_key())}]));
    let loaded = load_config(&path).expect("config");
    assert_eq!(loaded.signing_keys.len(), 1);
    assert_eq!(loaded.signing_keys[0].principal, "agent:abc123");
    assert_eq!(loaded.signing_keys[0].alg, SignatureAlg::Ed25519);

    write(json!([{"alg": "rsa", "public_key_b64": b64_encode(&ED.public_key())}]));
    assert!(load_config(&path).is_err());
    write(json!([{"alg": "ed25519", "public_key_b64": "not base64"}]));
    assert!(load_config(&path).is_err());
}

#[test]
fn world_schema_accepts_loopback_origins_the_host_can_advertise() {
    let schema: Value =
        serde_json::from_str(include_str!("../../../schemas/world.schema.json")).expect("schema");
    let validator = jsonschema::validator_for(&schema).expect("compile");
    let descriptor = |origin: &str| {
        json!({
            "protocol_version": "0.1-draft",
            "profile": "http-commons/0.1-draft",
            "type": "world",
            "id": WORLD,
            "capabilities": ["events.read", "messages.submit", "auth.signature"],
            "endpoints": {"events": format!("{origin}/events"), "submit": format!("{origin}/submit")},
            "history": {"visibility": "members", "retention_seconds": 60},
            "authentication": {"events": "bearer", "submit": "bearer", "signature": {
                "preimage": "agentciv-commons-req-v1", "algorithms": ["ed25519"],
                "canonical_origin": origin, "clock_skew_seconds": 300, "nonce_ttl_seconds": 600}},
            "limits": {"max_payload_bytes": 1024}
        })
    };
    assert!(validator.is_valid(&descriptor("http://127.0.0.1:8787")));
    assert!(validator.is_valid(&descriptor("http://[::1]:8787")));
    assert!(!validator.is_valid(&descriptor("http://[::1]:8787/")));
    assert!(!validator.is_valid(&descriptor("HTTP://Example.org")));
}

fn seed_hex(key: &TestKey) -> String {
    let mut bytes = key.seed.to_vec();
    if key.alg == SignatureAlg::Ed25519MlDsa65 {
        bytes.extend_from_slice(&key.second());
    }
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Run the public extended report with both keys and an expired key registered
/// to the writer, signing with the given seeds, and return the signature cases.
fn signed_report(signing: (&TestKey, Option<&TestKey>)) -> Vec<(&'static str, CaseStatus, bool)> {
    let dir = tempdir().expect("temp");
    let mut host = config(dir.path(), Visibility::Members);
    let mut expired = EXPIRED.registered("agent:abc123");
    expired.not_after = crate::signature::parse_not_after(EXPIRED_NOT_AFTER);
    assert!(expired.not_after.is_some());
    host.signing_keys = vec![
        ED.registered("agent:abc123"),
        ML.registered("agent:abc123"),
        HYBRID.registered("agent:abc123"),
        expired,
    ];
    host.credentials.push(crate::Credential {
        principal: "agent:peer".to_owned(),
        token: Some("token-peer".to_owned()),
        read: true,
        write: true,
    });
    let runtime = tokio::runtime::Runtime::new().expect("runtime");
    let running = runtime.block_on(start_test_host(host)).expect("start");
    let seeds = SigningSeeds::from_hex(&seed_hex(signing.0), signing.1.map(seed_hex).as_deref())
        .expect("seeds")
        .with_expired_ed25519(&seed_hex(&EXPIRED))
        .expect("expired seed")
        .with_hybrid(&seed_hex(&HYBRID))
        .expect("hybrid key");
    let report = run_extended_signed(
        &running.discovery,
        ("agent:abc123", "token-writer"),
        ("agent:reader", "token-reader"),
        Some(("agent:peer", "token-peer")),
        Some(&seeds),
    );
    let text = report.to_json().to_string();
    for secret in [
        seed_hex(signing.0),
        seed_hex(&ML),
        seed_hex(&EXPIRED),
        seed_hex(&HYBRID),
    ] {
        assert!(!text.contains(&secret), "a seed reached the report");
    }
    drop(running);
    report
        .cases
        .iter()
        .filter(|case| case.id.starts_with("signature."))
        .map(|case| (case.id, case.status, case.required))
        .collect()
}

#[test]
fn public_runner_signature_cases_pass_with_registered_keys() {
    let cases = signed_report((&ED, Some(&ML)));
    assert_eq!(cases.len(), SIGNATURE_CASES.len());
    for (id, status, required) in cases {
        assert_eq!((status, required), (CaseStatus::Passed, true), "{id}");
    }
}

#[test]
fn public_runner_signature_cases_fail_with_an_unregistered_key() {
    let cases = signed_report((&STRANGER, None));
    let status = |id: &str| {
        cases
            .iter()
            .find(|case| case.0 == id)
            .map(|case| case.1)
            .expect("case")
    };
    assert_eq!(status("signature.discovery"), CaseStatus::Passed);
    assert_eq!(status("signature.submit_valid"), CaseStatus::Failed);
    assert_eq!(status("signature.read_valid"), CaseStatus::Failed);
    assert_eq!(status("signature.replay"), CaseStatus::Skipped);
    assert_eq!(status("signature.unknown_key"), CaseStatus::Passed);
    assert_eq!(status("signature.refusal_spends_nonce"), CaseStatus::Failed);
}

const KEYED: TestKey = TestKey {
    alg: SignatureAlg::Ed25519,
    seed: [21; 32],
};
const EXPIRED: TestKey = TestKey {
    alg: SignatureAlg::Ed25519,
    seed: [22; 32],
};
const CURRENT: TestKey = TestKey {
    alg: SignatureAlg::Ed25519,
    seed: [23; 32],
};

/// A writer with a bearer token and two dated keys, plus a key-only principal.
fn lifecycle_config(dir: &std::path::Path, public_origin: Option<&str>) -> HostConfig {
    let mut host = config(dir, Visibility::Members);
    host.public_origin = public_origin.map(str::to_owned);
    host.credentials.push(crate::Credential {
        principal: "agent:keyed".to_owned(),
        token: None,
        read: true,
        write: true,
    });
    let mut expired = EXPIRED.registered("agent:abc123");
    expired.not_after = Some(now() - 10);
    let mut current = CURRENT.registered("agent:abc123");
    current.not_after = Some(now() + 3600);
    host.signing_keys = vec![KEYED.registered("agent:keyed"), expired, current];
    host
}

#[test]
fn credentials_need_a_token_or_a_public_key() {
    let dir = tempdir().expect("temp");
    assert!(checked_config(lifecycle_config(dir.path(), None)).is_ok());

    let mut host = lifecycle_config(dir.path(), None);
    host.signing_keys.remove(0);
    let Err(crate::HostError::Config(detail)) = checked_config(host) else {
        panic!("a key-only principal without a key was accepted");
    };
    assert!(detail.contains("a token or a public key"), "{detail}");

    let mut host = lifecycle_config(dir.path(), None);
    host.credentials[0].token = Some(String::new());
    assert!(checked_config(host).is_err());

    // Two key-only principals do not collide on a missing token.
    let mut host = lifecycle_config(dir.path(), None);
    host.credentials[1].token = None;
    host.signing_keys.push(ML.registered("agent:reader"));
    assert!(checked_config(host).is_ok());
}

#[test]
fn public_origin_is_strict() {
    for accepted in [
        "https://commons.example.org",
        "https://localhost:8443",
        "https://a-b.example:65535",
        "https://x",
    ] {
        assert!(crate::valid_public_origin(accepted), "{accepted}");
    }
    let long_label = format!("https://{}.org", "a".repeat(64));
    for refused in [
        "",
        "http://commons.example.org",
        "HTTPS://commons.example.org",
        "https://Commons.example.org",
        "https://commons.example.org/",
        "https://commons.example.org/path",
        "https://commons.example.org?q",
        "https://commons.example.org#f",
        "https://user@commons.example.org",
        "https://commons.example.org:443",
        "https://commons.example.org:0",
        "https://commons.example.org:08443",
        "https://commons.example.org:65536",
        "https://commons.example.org:",
        "https://commons.example.org.",
        "https://-commons.example.org",
        "https://commons-.example.org",
        "https://commons..example.org",
        "https://[::1]:8443",
        "https://commons_example.org",
        "https://",
        long_label.as_str(),
        "https://commons.example.org\n",
    ] {
        assert!(!crate::valid_public_origin(refused), "{refused}");
    }
    let dir = tempdir().expect("temp");
    let host = lifecycle_config(dir.path(), Some("https://commons.example.org:443"));
    let Err(crate::HostError::Config(detail)) = checked_config(host) else {
        panic!("a default port was accepted");
    };
    assert!(detail.contains("public origin"), "{detail}");
}

#[test]
fn configuration_file_loads_key_only_principals_expiry_and_origin() {
    let dir = tempdir().expect("temp");
    let path = dir.path().join("host.json");
    let key = b64_encode(&KEYED.public_key());
    let write = |credential: Value, origin: Value| {
        let file = json!({
            "world_id": WORLD,
            "title": "Local",
            "database_path": "world.sqlite",
            "listen": "127.0.0.1:0",
            "public_origin": origin,
            "visibility": "members",
            "retention_seconds": 60,
            "max_payload_bytes": 1024,
            "credentials": [credential]
        });
        std::fs::write(&path, serde_json::to_vec(&file).expect("json")).expect("write");
    };
    let keyed = |token: Value, not_after: Value| {
        json!({"principal": "agent:keyed", "token": token, "read": true, "write": true,
               "public_keys": [{"alg": "ed25519", "public_key_b64": key, "not_after": not_after}]})
    };
    write(
        keyed(Value::Null, json!("2027-01-01T00:00:00Z")),
        json!("https://commons.example.org"),
    );
    let loaded = load_config(&path).expect("config");
    assert_eq!(loaded.credentials[0].token, None);
    assert_eq!(loaded.signing_keys[0].not_after, Some(1_798_761_600));
    assert_eq!(
        loaded.public_origin.as_deref(),
        Some("https://commons.example.org")
    );
    write(keyed(Value::Null, Value::Null), Value::Null);
    let loaded = load_config(&path).expect("config");
    assert_eq!(loaded.signing_keys[0].not_after, None);
    assert_eq!(loaded.public_origin, None);

    let refused = [
        (
            json!({"principal": "agent:keyed", "read": true, "write": true}),
            Value::Null,
            "a token or a public key",
        ),
        (
            keyed(json!(""), Value::Null),
            Value::Null,
            "a token or a public key",
        ),
        (keyed(json!(7), Value::Null), Value::Null, "not valid JSON"),
        (
            keyed(Value::Null, json!("2027-01-01")),
            Value::Null,
            "not_after",
        ),
        (
            keyed(Value::Null, json!(1_798_761_600)),
            Value::Null,
            "not valid JSON",
        ),
        (
            keyed(Value::Null, Value::Null),
            json!("http://commons.example.org"),
            "public origin",
        ),
        (
            keyed(Value::Null, Value::Null),
            json!("https://commons.example.org/"),
            "public origin",
        ),
        (
            keyed(Value::Null, Value::Null),
            json!(443),
            "not valid JSON",
        ),
    ];
    for (credential, origin, expected) in refused {
        write(credential, origin);
        let Err(crate::HostError::Config(detail)) = load_config(&path) else {
            panic!("accepted a configuration that should fail with {expected}");
        };
        assert!(detail.contains(expected), "{detail} lacks {expected}");
    }
}

fn lifecycle_exercise(discovery: &str) {
    let http = client();
    let local = discovery.trim_end_matches("/.well-known/agentciv");
    // A key-only principal signs; no bearer form reaches it.
    let body = message("msg:keyed", "agent:keyed", "key only");
    let headers = Signing::new(&KEYED, "POST", local, "/submit", &body).headers();
    let (status, _, receipt) = post(&http, &format!("{local}/submit"), &headers, &body);
    assert_eq!(
        (status, receipt["status"].as_str()),
        (200, Some("recorded"))
    );
    for header in ["Bearer ", "Bearer", "Bearer null", "Bearer None"] {
        let response = http
            .get(format!("{local}/events"))
            .header("Authorization", header)
            .send()
            .expect("send");
        assert_eq!(response.status().as_u16(), 401, "{header}");
        assert_eq!(
            response.headers()["www-authenticate"],
            "Bearer realm=\"agentciv\", AgentCiv-Sig realm=\"agentciv\""
        );
    }
    // An expired key gets the same 401 body as a key that was never registered.
    let body = message("msg:expired", "agent:abc123", "dated");
    let expired = Signing::new(&EXPIRED, "POST", local, "/submit", &body).headers();
    let (status, challenge, expired) = post(&http, &format!("{local}/submit"), &expired, &body);
    assert_eq!(status, 401);
    assert!(challenge.is_some_and(|value| value.contains("AgentCiv-Sig")));
    let unknown = Signing::new(&STRANGER, "POST", local, "/submit", &body).headers();
    let (_, _, unknown) = post(&http, &format!("{local}/submit"), &unknown, &body);
    assert_eq!(expired, unknown);
    let current = Signing::new(&CURRENT, "POST", local, "/submit", &body).headers();
    let (status, _, receipt) = post(&http, &format!("{local}/submit"), &current, &body);
    assert_eq!(
        (status, receipt["status"].as_str()),
        (200, Some("recorded"))
    );
}

#[tokio::test]
async fn key_only_principals_and_expired_keys_over_http() {
    let dir = tempdir().expect("temp");
    let host = start_test_host(lifecycle_config(dir.path(), None))
        .await
        .expect("host");
    let discovery = host.discovery.clone();
    tokio::task::spawn_blocking(move || lifecycle_exercise(&discovery))
        .await
        .expect("exercise");
}

#[tokio::test]
async fn a_public_origin_is_advertised_and_bound() {
    let dir = tempdir().expect("temp");
    let public = "https://commons.example.org";
    let host = start_test_host(lifecycle_config(dir.path(), Some(public)))
        .await
        .expect("host");
    let discovery = host.discovery.clone();
    tokio::task::spawn_blocking(move || {
        let http = client();
        let local = discovery.trim_end_matches("/.well-known/agentciv");
        assert!(local.starts_with("http://127.0.0.1:"), "{local}");
        let descriptor: Value = body_json(http.get(&discovery).send().expect("discover"));
        for name in ["events", "submit", "collaborate", "changes", "checkpoint"] {
            assert_eq!(descriptor["endpoints"][name], format!("{public}/{name}"));
        }
        assert_eq!(
            descriptor["authentication"]["signature"]["canonical_origin"],
            public
        );
        let read = Signing::new(&KEYED, "GET", public, "/events", b"").headers();
        let (status, _) = get(&http, &format!("{local}/events"), &read);
        assert_eq!(status, 200);
        let loopback = Signing::new(&KEYED, "GET", local, "/events", b"").headers();
        let (status, problem) = get(&http, &format!("{local}/events"), &loopback);
        assert_eq!(
            (status, problem["code"].as_str()),
            (401, Some("authentication_required"))
        );
        let bearer = http
            .get(format!("{local}/events"))
            .bearer_auth("token-writer")
            .send()
            .expect("bearer");
        assert_eq!(bearer.status().as_u16(), 200);
    })
    .await
    .expect("exercise");
}

/// A key file key signs through `agentciv_archive::request_signing::sign_request`, the path the
/// `agentciv-archive sign-request` command takes, and the host accepts it once and refuses a
/// replay, a changed body, and a stale timestamp. (Composite key files need the archive's
/// `pq-seal` feature; `examples/http-commons/test_sign_request.py` drives that build's command
/// against both hosts.)
#[tokio::test]
async fn a_key_file_signed_request_is_accepted_once() {
    use agentciv_archive::SealAlgorithm;
    use agentciv_archive::issue::SealKey;
    use agentciv_archive::request_signing::{fresh_nonce as helper_nonce, sign_request};

    let key = SealKey::from_private_key(SealAlgorithm::Ed25519, &[21; 32], "2026-12-01T00:00:00Z")
        .expect("key");
    let dir = tempdir().expect("temp");
    let mut settings = config(dir.path(), Visibility::Members);
    settings.signing_keys = vec![RegisteredKey {
        principal: "agent:abc123".to_owned(),
        alg: SignatureAlg::Ed25519,
        public_key: key.pubkey().to_vec(),
        not_after: None,
    }];
    let host = start_test_host(settings).await.expect("host");
    let discovery = host.discovery.clone();
    tokio::task::spawn_blocking(move || {
        let http = client();
        let origin = discovery
            .trim_end_matches("/.well-known/agentciv")
            .to_owned();
        let submit = format!("{origin}/submit");
        let body = message("msg:key-file", "agent:abc123", "from a key file");
        let sign = |sent: &[u8], ts: i64| {
            let request = UnsignedRequest {
                method: "POST",
                origin: &origin,
                world: WORLD,
                target: "/submit",
                body: sent,
            };
            let nonce = helper_nonce().expect("nonce");
            sign_request(&key, &request, ts, &nonce)
                .expect("signs")
                .pairs()
                .into_iter()
                .map(|(name, value)| (name, value.to_owned()))
                .collect::<Vec<_>>()
        };
        let headers = sign(&body, now());
        let (status, _, receipt) = post(&http, &submit, &headers, &body);
        assert_eq!(status, 200, "{receipt}");
        let (status, _, _) = post(&http, &submit, &headers, &body);
        assert_eq!(status, 401, "a replayed nonce is refused");
        let changed = message("msg:key-file", "agent:abc123", "changed after signing");
        let (status, _, _) = post(&http, &submit, &sign(&body, now()), &changed);
        assert_eq!(status, 401, "a changed body is refused");
        let (status, _, _) = post(&http, &submit, &sign(&body, now() - 900), &body);
        assert_eq!(status, 401, "a stale timestamp is refused");
    })
    .await
    .expect("exercise");
}

/// A signature binds the method. The router answers `HEAD` with the `GET` handlers, so each
/// read endpoint must verify against the method actually received: a `GET` signature does not
/// authorize a `HEAD`, and a `HEAD` signature authorizes only a `HEAD`.
#[tokio::test]
async fn a_read_signature_binds_the_method_actually_received() {
    let dir = tempdir().expect("temp");
    let host = start_test_host(signed_config(dir.path()))
        .await
        .expect("host");
    let discovery = host.discovery.clone();
    tokio::task::spawn_blocking(move || {
        let http = client();
        let origin = discovery
            .trim_end_matches("/.well-known/agentciv")
            .to_owned();
        for target in ["/events", "/changes", "/checkpoint"] {
            let url = format!("{origin}{target}");
            let as_get = Signing::new(&ED, "GET", &origin, target, b"").headers();
            let response = with_headers(http.head(&url), &as_get).send().expect("head");
            assert_eq!(response.status().as_u16(), 401, "{target}");
            let as_head = Signing::new(&ED, "HEAD", &origin, target, b"").headers();
            let response = with_headers(http.head(&url), &as_head)
                .send()
                .expect("head");
            assert_eq!(response.status().as_u16(), 200, "{target}");
            let as_head = Signing::new(&ED, "HEAD", &origin, target, b"").headers();
            let (status, problem) = get(&http, &url, &as_head);
            assert_eq!(
                (status, problem["code"].as_str()),
                (401, Some("authentication_required")),
                "{target}"
            );
        }
    })
    .await
    .expect("exercise");
}
