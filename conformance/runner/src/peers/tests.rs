//! The `peers.*` cases against scripted loopback hosts: each way a host can get the extension
//! wrong fails its own case, and the runner's signature backend gives every recorded vector
//! its expected result through the shared verifier.
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};

use agentciv_archive::issue::SealKey;
use agentciv_archive::peer_list::verify_peer_list;
use agentciv_archive::peer_list_issue::{SignPeerListOptions, sign_peer_list};
use agentciv_archive::seal::encode_base64;
use agentciv_archive::timestamp::format_utc_seconds;

use super::*;

const VECTORS: &str = include_str!("../../../vectors/peer-list-vectors.json");
const WORLD: &str = "civ:test";

struct Reply {
    status: &'static str,
    headers: Vec<(&'static str, String)>,
    body: Vec<u8>,
    /// Bytes actually written after the headers; `HEAD` replies write none.
    sent: Vec<u8>,
}

impl Reply {
    fn new(status: &'static str, media: &str, body: &[u8]) -> Self {
        Self {
            status,
            headers: vec![("Content-Type", media.to_owned())],
            body: body.to_vec(),
            sent: body.to_vec(),
        }
    }

    fn with(mut self, name: &'static str, value: &str) -> Self {
        self.headers.retain(|(header, _)| *header != name);
        self.headers.push((name, value.to_owned()));
        self
    }

    fn without(mut self, name: &str) -> Self {
        self.headers.retain(|(header, _)| *header != name);
        self
    }

    fn headers_only(mut self) -> Self {
        self.sent.clear();
        self
    }
}

/// A scripted loopback host. It answers until dropped.
struct Mock {
    origin: String,
    stop: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

impl Drop for Mock {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(handle) = self.handle.take() {
            handle.join().unwrap();
        }
    }
}

/// `respond` gets the method, the request target, and the lowercased header block.
fn mock(respond: impl Fn(&str, &str, &str) -> Reply + Send + 'static) -> Mock {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let origin = format!("http://{}", listener.local_addr().unwrap());
    let stop = Arc::new(AtomicBool::new(false));
    let stopped = Arc::clone(&stop);
    let handle = thread::spawn(move || {
        while !stopped.load(Ordering::SeqCst) {
            let Ok((mut stream, _)) = listener.accept() else {
                thread::sleep(Duration::from_millis(2));
                continue;
            };
            stream.set_nonblocking(false).unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(3)))
                .unwrap();
            let mut request = Vec::new();
            let mut buffer = [0_u8; 4096];
            let end = loop {
                if let Some(at) = request.windows(4).position(|part| part == b"\r\n\r\n") {
                    break at + 4;
                }
                let read = stream.read(&mut buffer).unwrap();
                assert!(read > 0, "request ended early");
                request.extend_from_slice(&buffer[..read]);
            };
            let head = String::from_utf8_lossy(&request[..end]).to_ascii_lowercase();
            let length = head
                .lines()
                .find_map(|line| line.strip_prefix("content-length: "))
                .and_then(|value| value.trim().parse::<usize>().ok())
                .unwrap_or(0);
            while request.len() - end < length {
                let read = stream.read(&mut buffer).unwrap();
                assert!(read > 0, "body ended early");
                request.extend_from_slice(&buffer[..read]);
            }
            let line = String::from_utf8_lossy(&request[..end]);
            let mut parts = line.lines().next().unwrap().split(' ');
            let (method, target) = (parts.next().unwrap(), parts.next().unwrap());
            let reply = respond(method, target, &head);
            let mut response = format!("HTTP/1.1 {}\r\nConnection: close\r\n", reply.status);
            for (name, value) in &reply.headers {
                response.push_str(&format!("{name}: {value}\r\n"));
            }
            response.push_str(&format!("Content-Length: {}\r\n\r\n", reply.body.len()));
            // A caller that stops reading at its own cap closes early; that is not a fault here.
            let _ = stream.write_all(response.as_bytes());
            let _ = stream.write_all(&reply.sent);
        }
    });
    Mock {
        origin,
        stop,
        handle: Some(handle),
    }
}

fn test_key(label: &str) -> SealKey {
    let seed: [u8; 32] = Sha256::digest(label.as_bytes()).into();
    SealKey::from_private_key(SealAlgorithm::Ed25519, &seed, "2026-12-01T00:00:00Z").unwrap()
}

fn stamp(seconds: i64) -> String {
    format_utc_seconds(seconds).unwrap()
}

/// A list for `world` at `origin`, issued a minute ago and valid for `lifetime` more seconds,
/// signed by the published issuing code with a deterministic test key.
fn signed_list(world: &str, origin: &str, lifetime: i64, key: &SealKey) -> Vec<u8> {
    let now = now_unix();
    let draft = json!({
        "list_version": "agentciv-peer-list/0.1-draft",
        "content_trust": "untrusted_peer_list",
        "outside_systems": "not_granted",
        "publisher_world_id": world,
        "publisher_origin": origin,
        "sequence": 1,
        "issued_at": stamp(now - 60),
        "not_after": stamp(now + lifetime),
        "entries": [{
            "peer_origin": "https://garden.example.net",
            "discovery_url": "https://garden.example.net/.well-known/agentciv",
            "consent": {
                "method": "peer_operator_agreed",
                "obtained_at": stamp(now - 3600),
                "statement": "Synthetic test entry; the operator of this made-up room agreed."
            }
        }]
    });
    let options = SignPeerListOptions {
        now,
        ..SignPeerListOptions::default()
    };
    sign_peer_list(&draft.to_string(), key, &options)
        .unwrap()
        .file
        .into_bytes()
}

fn room_key(key: &SealKey) -> Value {
    json!({"alg": "ed25519", "key_id": key.key_id(), "public_key_b64": encode_base64(key.pubkey())})
}

fn descriptor(origin: &str, room_keys: Value) -> Value {
    json!({
        "protocol_version": "0.1-draft",
        "profile": "http-commons/0.1-draft",
        "type": "world",
        "id": WORLD,
        "capabilities": ["events.read", "messages.submit", "discovery.peers"],
        "endpoints": {
            "events": format!("{origin}/events"),
            "submit": format!("{origin}/submit"),
            "peers": format!("{origin}{PEERS_PATH}")
        },
        "history": {"visibility": "members", "retention_seconds": 86400},
        "authentication": {"events": "bearer", "submit": "bearer", "peers": "none"},
        "limits": {"max_payload_bytes": 4096},
        "room_keys": room_keys
    })
}

fn etag_of(body: &[u8]) -> String {
    format!("\"{}\"", sha256_hex(body))
}

/// What a correct host answers for the list path.
fn correct(method: &str, list: &[u8]) -> Reply {
    let found = Reply::new("200 OK", "application/json", list)
        .with("ETag", &etag_of(list))
        .with("Cache-Control", "public, max-age=3600");
    match method {
        "GET" => found,
        "HEAD" => found.headers_only(),
        _ => Reply::new("405 Method Not Allowed", "text/plain", b"").with("Allow", "GET,HEAD"),
    }
}

fn client() -> Client {
    Client::builder()
        .timeout(Duration::from_secs(5))
        .no_proxy()
        .build()
        .unwrap()
}

/// Run the cases against `host` with a descriptor naming `room_keys`.
fn cases_against(host: &Mock, room_keys: Value) -> Vec<Case> {
    let world = descriptor(&host.origin, room_keys);
    let discovery = Url::parse(&format!("{}/.well-known/agentciv", host.origin)).unwrap();
    let client = client();
    let mut cases = Vec::new();
    run(
        &PeersInput {
            client: &client,
            world: &world,
            discovery: &discovery,
            writer: Party {
                principal: "agent:writer",
                token: "token-writer",
            },
            reader: Party {
                principal: "agent:reader",
                token: "token-reader",
            },
            seeds: None,
        },
        &mut cases,
    );
    assert_eq!(
        cases.iter().map(|case| case.id).collect::<Vec<_>>(),
        PEERS_CASES
    );
    cases
}

/// A host that serves a correct list, except that `change` may replace any reply.
fn host_with(
    lifetime: i64,
    change: impl Fn(&str, &str, &str, &[u8]) -> Option<Reply> + Send + 'static,
) -> (Mock, Value) {
    let key = test_key("room");
    let keys = json!([room_key(&key)]);
    // The list names its origin, so it is signed once the mock's address is known.
    let slot: Arc<std::sync::OnceLock<Vec<u8>>> = Arc::new(std::sync::OnceLock::new());
    let served = Arc::clone(&slot);
    let host = mock(move |method, target, head| {
        let list = served.get().expect("the list is signed before any request");
        change(method, target, head, list).unwrap_or_else(|| correct(method, list))
    });
    slot.set(signed_list(WORLD, &host.origin, lifetime, &key))
        .unwrap();
    (host, keys)
}

fn status_of<'a>(cases: &'a [Case], id: &str) -> (CaseStatus, &'a str) {
    let case = cases.iter().find(|case| case.id == id).unwrap();
    (case.status, case.detail.as_str())
}

#[test]
fn a_host_that_does_not_advertise_the_extension_is_skipped_as_untested() {
    let mut world = descriptor("http://127.0.0.1:9", json!([]));
    world["capabilities"] = json!(["events.read", "messages.submit"]);
    let discovery = Url::parse("http://127.0.0.1:9/.well-known/agentciv").unwrap();
    let client = client();
    let mut cases = Vec::new();
    // Port 9 answers nothing: a request here would fail the run instead of skipping it.
    run(
        &PeersInput {
            client: &client,
            world: &world,
            discovery: &discovery,
            writer: Party {
                principal: "a",
                token: "t",
            },
            reader: Party {
                principal: "b",
                token: "u",
            },
            seeds: None,
        },
        &mut cases,
    );
    assert_eq!(cases.len(), PEERS_CASES.len());
    for case in &cases {
        assert_eq!(case.status, CaseStatus::Skipped);
        assert!(!case.required);
        assert!(
            case.detail
                .ends_with("the peer list extension was not tested")
        );
    }
    let report = Report {
        cases,
        scope: "credentialed-extended",
    };
    assert!(report.passed(), "an optional skip does not fail a report");
    assert_eq!(
        run_peers_expiry("http://127.0.0.1:9/.well-known/agentciv").cases[0].id,
        "peers_expiry.observation"
    );
}

#[test]
fn a_correct_host_passes_every_case_and_the_report_names_what_was_compared() {
    let (host, keys) = host_with(7 * 86_400, |_, _, _, _| None);
    let cases = cases_against(&host, keys);
    for case in &cases {
        assert_eq!(
            case.status,
            CaseStatus::Passed,
            "{}: {}",
            case.id,
            case.detail
        );
        assert!(case.required);
    }
    let compared = &cases[6].evidence.as_ref().unwrap()["same_bytes_for"];
    assert_eq!(compared.as_array().unwrap().len(), 7);
    assert!(
        !compared
            .as_array()
            .unwrap()
            .contains(&json!("valid_request_signature")),
        "no seed was supplied, so the report must not claim a valid signature was compared"
    );
}

#[test]
fn descriptor_faults_fail_discovery_and_skip_the_rest() {
    let key = test_key("room");
    let origin = "http://127.0.0.1:8787";
    let discovery = Url::parse(&format!("{origin}/.well-known/agentciv")).unwrap();
    let good = descriptor(origin, json!([room_key(&key)]));
    let (url, ids) = check_discovery(&good, &discovery).unwrap();
    assert_eq!(url.path(), PEERS_PATH);
    assert_eq!(ids, [key.key_id().to_owned()]);
    let other = room_key(&test_key("another"));
    type Fault = Box<dyn Fn(&mut Value)>;
    let faults: Vec<(Fault, &str)> = vec![
        (
            Box::new(|world| world["endpoints"]["peers"] = json!("http://127.0.0.1:1/x")),
            "peers endpoint has a different origin",
        ),
        (
            Box::new(|world| {
                world["endpoints"]["peers"] = json!("http://127.0.0.1:8787/peers.json");
            }),
            "the peers endpoint is not /.well-known/agentciv-peers.json",
        ),
        (
            Box::new(|world| {
                world["endpoints"]["peers"] =
                    json!("http://127.0.0.1:8787/.well-known/agentciv-peers.json?v=1");
            }),
            "the peers endpoint is not /.well-known/agentciv-peers.json",
        ),
        (
            Box::new(|world| world["endpoints"]["peers"] = Value::Null),
            "missing peers endpoint",
        ),
        (
            Box::new(|world| world["authentication"]["peers"] = json!("bearer")),
            "the peers endpoint must be declared unauthenticated",
        ),
        (
            Box::new(|world| world["room_keys"] = Value::Null),
            "room_keys is missing",
        ),
        (
            Box::new(|world| world["room_keys"] = json!([])),
            "room_keys must hold 1 to 4 keys",
        ),
        (
            Box::new(|world| world["room_keys"] = json!([{}, {}, {}, {}, {}])),
            "room_keys must hold 1 to 4 keys",
        ),
        (
            Box::new(|world| world["room_keys"][0]["alg"] = json!("slh-dsa-sha2-128s")),
            "a room key names an algorithm a peer list cannot carry",
        ),
        (
            Box::new(|world| world["room_keys"][0]["alg"] = json!("rsa")),
            "a room key names an algorithm a peer list cannot carry",
        ),
        (
            Box::new(|world| world["room_keys"][0]["public_key_b64"] = json!("QUJ=")),
            "a room key is not canonical base64",
        ),
        (
            Box::new(|world| world["room_keys"][0]["public_key_b64"] = json!("QUJD")),
            "a room key has the wrong length for its algorithm",
        ),
        (
            Box::new(|world| world["room_keys"][0]["key_id"] = json!("0".repeat(64))),
            "a room key id is not derived from its algorithm and key",
        ),
        (
            Box::new(|world| {
                let again = world["room_keys"][0].clone();
                world["room_keys"] = json!([again.clone(), again]);
            }),
            "a room key is listed twice",
        ),
    ];
    for (fault, detail) in faults {
        let mut world = good.clone();
        fault(&mut world);
        assert_eq!(check_discovery(&world, &discovery).unwrap_err(), detail);
    }
    // Two distinct keys are both pinned, in order.
    let mut two = good.clone();
    two["room_keys"] = json!([room_key(&key), other]);
    assert_eq!(check_discovery(&two, &discovery).unwrap().1.len(), 2);

    // Through the public entry: the fault fails `peers.discovery` and nothing is requested.
    let mut world = good;
    world["authentication"]["peers"] = json!("bearer");
    let mut cases = Vec::new();
    let client = client();
    run(
        &PeersInput {
            client: &client,
            world: &world,
            discovery: &discovery,
            writer: Party {
                principal: "a",
                token: "t",
            },
            reader: Party {
                principal: "b",
                token: "u",
            },
            seeds: None,
        },
        &mut cases,
    );
    assert_eq!(cases[0].status, CaseStatus::Failed);
    for case in &cases[1..] {
        assert_eq!(
            (case.status, case.required, case.detail.as_str()),
            (CaseStatus::Skipped, true, NO_DISCOVERY)
        );
    }
}

#[test]
fn an_unreachable_list_fails_the_fetch_and_skips_the_rest() {
    let key = test_key("room");
    // A listener that is closed again: the descriptor is fine, the endpoint answers nothing.
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let origin = format!("http://{}", listener.local_addr().unwrap());
    drop(listener);
    let host = Mock {
        origin,
        stop: Arc::new(AtomicBool::new(true)),
        handle: None,
    };
    let cases = cases_against(&host, json!([room_key(&key)]));
    assert_eq!(cases[0].status, CaseStatus::Passed);
    assert_eq!(cases[1].status, CaseStatus::Failed);
    assert!(cases[1].detail.starts_with("peer list request failed"));
    for case in &cases[2..] {
        assert_eq!(
            (case.status, case.detail.as_str()),
            (CaseStatus::Skipped, NO_FETCH)
        );
    }
}

#[test]
fn each_response_fault_fails_the_fetch_case() {
    type Fault = fn(&str, &[u8]) -> Option<Reply>;
    let faults: [(Fault, &str); 9] = [
        (
            |method, _| (method == "GET").then(|| Reply::new("404 Not Found", "text/plain", b"")),
            "expected HTTP 200, got 404 Not Found",
        ),
        (
            |method, list| {
                (method == "GET").then(|| correct(method, list).with("Content-Type", "text/plain"))
            },
            "expected Content-Type: application/json",
        ),
        (
            |method, list| (method == "GET").then(|| correct(method, list).with("ETag", "\"abc\"")),
            "ETag is not the quoted SHA-256 of the list bytes",
        ),
        (
            |method, list| {
                (method == "GET").then(|| correct(method, list).without("Cache-Control"))
            },
            "the peer list response has no Cache-Control",
        ),
        (
            |method, list| {
                (method == "GET")
                    .then(|| correct(method, list).with("Cache-Control", "public, max-age=3601"))
            },
            "Cache-Control needs max-age of at most 3600 seconds",
        ),
        (
            |method, list| {
                (method == "GET").then(|| correct(method, list).with("Cache-Control", "max-age=60"))
            },
            "Cache-Control must be public: the list is the same for every caller",
        ),
        (
            |method, list| (method == "HEAD").then(|| correct("HEAD", list).without("ETag")),
            "HEAD: ETag is not the quoted SHA-256 of the list bytes",
        ),
        (
            |method, _| {
                (method == "HEAD").then(|| Reply::new("405 Method Not Allowed", "text/plain", b""))
            },
            "HEAD: expected HTTP 200, got 405 Method Not Allowed",
        ),
        (
            |method, list| {
                (method == "HEAD").then(|| correct("HEAD", &list[1..]).with("ETag", &etag_of(list)))
            },
            "HEAD Content-Length is not the list's length",
        ),
    ];
    for (fault, detail) in faults {
        let (host, keys) = host_with(7 * 86_400, move |method, _, head, list| {
            // Only the plain first requests are altered, so later cases see a correct host.
            let plain = !head.contains("authorization:") && !head.contains("x-agentciv");
            plain.then(|| fault(method, list)).flatten()
        });
        let cases = cases_against(&host, keys);
        assert_eq!(
            status_of(&cases, "peers.fetch"),
            (CaseStatus::Failed, detail)
        );
    }
}

#[test]
fn a_list_that_is_too_large_or_not_a_list_fails_the_structure_case() {
    let (host, keys) = host_with(7 * 86_400, |method, _, _, _| {
        let body = vec![b' '; MAX_PEER_LIST_BYTES + 5];
        (method == "GET").then(|| correct("GET", &body))
    });
    let cases = cases_against(&host, keys);
    // The body is read one byte past the cap and no further.
    assert_eq!(cases[1].status, CaseStatus::Failed);
    assert_eq!(
        status_of(&cases, "peers.entries"),
        (CaseStatus::Failed, "peer list refused: peer_list_too_large")
    );
    for id in ["peers.binding", "peers.signature", "peers.freshness"] {
        assert_eq!(status_of(&cases, id), (CaseStatus::Skipped, EARLIER_CHECK));
    }

    let (host, keys) = host_with(7 * 86_400, |method, _, _, _| {
        (method != "POST" && method != "PUT" && method != "DELETE")
            .then(|| correct(method, b"{\"entries\": []}"))
    });
    let cases = cases_against(&host, keys);
    assert_eq!(status_of(&cases, "peers.fetch").0, CaseStatus::Passed);
    assert_eq!(
        status_of(&cases, "peers.entries"),
        (
            CaseStatus::Failed,
            "peer list refused: invalid_peer_list_schema"
        )
    );
}

#[test]
fn binding_signature_and_freshness_faults_fail_their_own_case() {
    // A list for another world: structure passes, binding fails, the rest is not reached.
    let key = test_key("room");
    let slot: Arc<std::sync::OnceLock<Vec<u8>>> = Arc::new(std::sync::OnceLock::new());
    let served = Arc::clone(&slot);
    let host = mock(move |method, _, _| correct(method, served.get().unwrap()));
    slot.set(signed_list("civ:elsewhere", &host.origin, 86_400, &key))
        .unwrap();
    let cases = cases_against(&host, json!([room_key(&key)]));
    assert_eq!(status_of(&cases, "peers.entries").0, CaseStatus::Passed);
    assert_eq!(
        status_of(&cases, "peers.binding"),
        (
            CaseStatus::Failed,
            "peer list refused: publisher_world_mismatch"
        )
    );
    assert_eq!(
        status_of(&cases, "peers.signature"),
        (CaseStatus::Skipped, EARLIER_CHECK)
    );
    drop(host);

    // A valid list signed by a key the descriptor does not publish.
    let (host, _) = host_with(86_400, |_, _, _, _| None);
    let cases = cases_against(&host, json!([room_key(&test_key("not the signer"))]));
    assert_eq!(status_of(&cases, "peers.binding").0, CaseStatus::Passed);
    assert_eq!(
        status_of(&cases, "peers.signature"),
        (CaseStatus::Failed, "peer list refused: untrusted_signer")
    );
    assert_eq!(
        status_of(&cases, "peers.freshness"),
        (CaseStatus::Skipped, EARLIER_CHECK)
    );
    drop(host);

    // A tampered entry: the signature no longer covers the served content.
    let (host, keys) = host_with(86_400, |method, _, _, list| {
        let text = String::from_utf8(list.to_vec()).unwrap();
        let changed = text.replace("garden.example.net", "orchard.example.net");
        Some(correct(method, changed.as_bytes()))
    });
    let cases = cases_against(&host, keys);
    assert_eq!(
        status_of(&cases, "peers.signature"),
        (
            CaseStatus::Failed,
            "peer list refused: cryptographic_verification_failed"
        )
    );
    drop(host);

    // A cache lifetime that reaches past `not_after`.
    let (host, keys) = host_with(600, |_, _, _, _| None);
    let cases = cases_against(&host, keys);
    assert_eq!(status_of(&cases, "peers.signature").0, CaseStatus::Passed);
    assert_eq!(
        status_of(&cases, "peers.freshness"),
        (
            CaseStatus::Failed,
            "Cache-Control max-age reaches past not_after"
        )
    );
}

#[test]
fn every_refusal_maps_to_one_case_in_contract_order() {
    let run = |result: Result<PeerListReport, PeerListError>| {
        let mut cases = Vec::new();
        verification_cases(&result, Some("public, max-age=1"), 0, &mut cases);
        cases
            .iter()
            .map(|case| case.status)
            .collect::<Vec<CaseStatus>>()
    };
    use CaseStatus::{Failed, Passed, Skipped};
    for (error, expected) in [
        (PeerListError::TooLarge, [Failed, Skipped, Skipped, Skipped]),
        (
            PeerListError::InvalidJson,
            [Failed, Skipped, Skipped, Skipped],
        ),
        (
            PeerListError::DuplicatePeer,
            [Failed, Skipped, Skipped, Skipped],
        ),
        (
            PeerListError::DuplicateSigner,
            [Failed, Skipped, Skipped, Skipped],
        ),
        (
            PeerListError::PublisherMismatch,
            [Passed, Failed, Skipped, Skipped],
        ),
        (
            PeerListError::PublisherWorldMismatch,
            [Passed, Failed, Skipped, Skipped],
        ),
        (
            PeerListError::Signature(SealError::KeyIdMismatch),
            [Passed, Passed, Failed, Skipped],
        ),
        (
            PeerListError::UntrustedSigner,
            [Passed, Passed, Failed, Skipped],
        ),
        (PeerListError::NotYetValid, [Passed, Passed, Passed, Failed]),
        (PeerListError::Expired, [Passed, Passed, Passed, Failed]),
    ] {
        assert_eq!(run(Err(error)), expected, "{error}");
    }
}

#[test]
fn a_credential_that_changes_the_answer_fails_its_case() {
    type Fault = fn(&str, &str, &[u8]) -> Option<Reply>;
    let faults: [(Fault, &str); 4] = [
        (
            |_, head, _| {
                head.contains("authorization: bearer agentciv-conformance")
                    .then(|| Reply::new("401 Unauthorized", "application/problem+json", b"{}"))
            },
            "unknown_bearer: expected the same 200 and bytes, got HTTP 401 Unauthorized",
        ),
        (
            |_, head, list| {
                head.contains("authorization: bearer token-reader")
                    .then(|| correct("GET", &[list, b" "].concat()))
            },
            "reader_bearer: expected the same 200 and bytes, got HTTP 200 OK",
        ),
        (
            |_, head, list| {
                (head.contains("x-agentciv-sig") && !head.contains("authorization"))
                    .then(|| correct("GET", list).with("ETag", "\"other\""))
            },
            "malformed_signature_headers: expected the same 200 and bytes, got HTTP 200 OK",
        ),
        (
            |target, _, _| {
                target
                    .contains('?')
                    .then(|| Reply::new("400 Bad Request", "text/plain", b""))
            },
            "query_string: expected the same 200 and bytes, got HTTP 400 Bad Request",
        ),
    ];
    for (fault, detail) in faults {
        let (host, keys) = host_with(86_400, move |method, target, head, list| {
            (method == "GET")
                .then(|| fault(target, head, list))
                .flatten()
        });
        let cases = cases_against(&host, keys);
        assert_eq!(
            status_of(&cases, "peers.credential_independent"),
            (CaseStatus::Failed, detail)
        );
        assert_eq!(status_of(&cases, "peers.methods").0, CaseStatus::Passed);
    }
}

#[test]
fn a_host_that_accepts_or_misreports_other_methods_fails_its_case() {
    type Fault = fn(&str, &[u8]) -> Option<Reply>;
    let faults: [(Fault, &str); 3] = [
        (
            |method, list| (method == "POST").then(|| correct("GET", list)),
            "POST: expected HTTP 405, got 200 OK",
        ),
        (
            |method, _| {
                (method == "PUT").then(|| Reply::new("405 Method Not Allowed", "text/plain", b""))
            },
            "PUT: Allow does not name GET and HEAD",
        ),
        (
            |method, _| {
                (method == "DELETE").then(|| {
                    Reply::new("405 Method Not Allowed", "text/plain", b"").with("Allow", "GET")
                })
            },
            "DELETE: Allow does not name GET and HEAD",
        ),
    ];
    for (fault, detail) in faults {
        let (host, keys) = host_with(86_400, move |method, _, _, list| fault(method, list));
        let cases = cases_against(&host, keys);
        assert_eq!(
            status_of(&cases, "peers.methods"),
            (CaseStatus::Failed, detail)
        );
    }
    // `Allow: GET, HEAD` with a space and in lower case names the same methods.
    let (host, keys) = host_with(86_400, |method, _, _, _| {
        matches!(method, "POST" | "PUT" | "DELETE").then(|| {
            Reply::new("405 Method Not Allowed", "text/plain", b"").with("Allow", "head, get")
        })
    });
    let cases = cases_against(&host, keys);
    assert_eq!(status_of(&cases, "peers.methods").0, CaseStatus::Passed);
}

/// A scripted host that also serves discovery, for the expiry observation.
fn expiring_host(
    lifetime: i64,
    after_expiry: impl Fn(&str, &str, &[u8], &Value) -> Option<Reply> + Send + 'static,
) -> Mock {
    let key = test_key("room");
    let keys = json!([room_key(&key)]);
    let slot: Arc<std::sync::OnceLock<(Vec<u8>, Value)>> = Arc::new(std::sync::OnceLock::new());
    let served = Arc::clone(&slot);
    let expires = now_unix() + lifetime;
    let host = mock(move |method, target, _| {
        let (list, world) = served.get().unwrap();
        let expired = now_unix() > expires;
        if expired && let Some(reply) = after_expiry(method, target, list, world) {
            return reply;
        }
        if target == "/.well-known/agentciv" {
            return Reply::new("200 OK", "application/json", world.to_string().as_bytes());
        }
        correct(method, list).with("Cache-Control", "public, max-age=0")
    });
    let list = signed_list(WORLD, &host.origin, lifetime, &key);
    slot.set((list, descriptor(&host.origin, keys))).unwrap();
    host
}

fn expiry_failure(host: &Mock) -> (usize, String) {
    let report = run_peers_expiry(&format!("{}/.well-known/agentciv", host.origin));
    assert!(!report.passed());
    let last = report.cases.last().unwrap();
    assert_eq!(last.id, "peers_expiry.observation");
    (report.cases.len() - 1, last.detail.clone())
}

fn not_found() -> Reply {
    let body = json!({"type": "https://agentciv.io/problems/not_found", "title": "Not found",
        "status": 404, "code": "not_found"});
    Reply::new(
        "404 Not Found",
        "application/problem+json",
        body.to_string().as_bytes(),
    )
    .with("Cache-Control", "no-store")
}

#[test]
fn a_host_that_keeps_serving_or_advertising_an_expired_list_fails_the_observation() {
    // Still served after `not_after`.
    let host = expiring_host(4, |_, _, _, _| None);
    let (passed, detail) = expiry_failure(&host);
    assert_eq!(
        (passed, detail.as_str()),
        (2, "expected HTTP 404, got 200 OK")
    );
    drop(host);

    // `GET` is 404 but `HEAD` still answers 200.
    let host = expiring_host(4, |method, target, _, _| {
        (method == "GET" && target == PEERS_PATH).then(not_found)
    });
    let (passed, detail) = expiry_failure(&host);
    assert_eq!(
        (passed, detail.as_str()),
        (2, "HEAD of an expired list is not an empty 404")
    );
    drop(host);

    // The path is 404 but the descriptor still advertises the capability.
    let host = expiring_host(4, |_, target, _, _| (target == PEERS_PATH).then(not_found));
    let (passed, detail) = expiry_failure(&host);
    assert_eq!(
        (passed, detail.as_str()),
        (3, "the descriptor still advertises an expired peer list")
    );
    drop(host);

    // A correct host: 404, and a descriptor without the capability or its two members.
    let host = expiring_host(4, |method, target, _, world| {
        if target == PEERS_PATH {
            return Some(if method == "HEAD" {
                not_found().headers_only()
            } else {
                not_found()
            });
        }
        let mut world = world.clone();
        world["capabilities"] = json!(["events.read", "messages.submit"]);
        world["endpoints"].as_object_mut().unwrap().remove("peers");
        world["authentication"]
            .as_object_mut()
            .unwrap()
            .remove("peers");
        Some(Reply::new(
            "200 OK",
            "application/json",
            world.to_string().as_bytes(),
        ))
    });
    let report = run_peers_expiry(&format!("{}/.well-known/agentciv", host.origin));
    assert!(report.passed(), "{:?}", report.cases);
    assert_eq!(
        report.cases.iter().map(|case| case.id).collect::<Vec<_>>(),
        PEERS_EXPIRY_CASES
    );
}

#[test]
fn the_expiry_observation_refuses_a_cache_lifetime_past_expiry_before_waiting() {
    let key = test_key("room");
    let slot: Arc<std::sync::OnceLock<(Vec<u8>, Value)>> = Arc::new(std::sync::OnceLock::new());
    let served = Arc::clone(&slot);
    let host = mock(move |method, target, _| {
        let (list, world) = served.get().unwrap();
        if target == "/.well-known/agentciv" {
            return Reply::new("200 OK", "application/json", world.to_string().as_bytes());
        }
        correct(method, list)
    });
    let list = signed_list(WORLD, &host.origin, 30, &key);
    slot.set((list, descriptor(&host.origin, json!([room_key(&key)]))))
        .unwrap();
    let (passed, detail) = expiry_failure(&host);
    assert_eq!(
        (passed, detail.as_str()),
        (1, "Cache-Control max-age reaches past not_after")
    );
}

#[test]
fn the_runner_backend_gives_every_recorded_vector_its_expected_result() {
    let vectors: Value = serde_json::from_str(VECTORS).unwrap();
    let cases = vectors["cases"].as_array().unwrap();
    assert_eq!(cases.len(), 33);
    let input_of = |case: &Value| {
        let spaces = usize::try_from(case["list_json_suffix_spaces"].as_u64().unwrap()).unwrap();
        format!(
            "{}{}",
            case["list_json"].as_str().unwrap(),
            " ".repeat(spaces)
        )
    };
    let mut valid = 0;
    for case in cases {
        let id = case["id"].as_str().unwrap();
        let options = &case["options"];
        let trusted: Vec<String> = options["trusted_key_ids"]
            .as_array()
            .unwrap()
            .iter()
            .map(|pin| pin.as_str().unwrap().to_owned())
            .collect();
        let previous = options["previous_case"]
            .as_str()
            .map(|wanted| input_of(cases.iter().find(|other| other["id"] == wanted).unwrap()));
        let result = verify_peer_list(
            &input_of(case),
            &PeerListOptions {
                now: parse_utc_seconds(options["now"].as_str().unwrap()).unwrap(),
                trusted_key_ids: &trusted,
                previous: previous.as_deref(),
                expect_origin: options["expect_origin"].as_str(),
                expect_world_id: None,
            },
            &RunnerVerifier,
        );
        match case["expected"]["error"].as_str() {
            Some(error) => assert_eq!(result.unwrap_err().code(), error, "{id}"),
            None => {
                let report = result.unwrap_or_else(|error| panic!("{id}: {error}"));
                assert_eq!(
                    report.content_sha256, case["expected"]["content_sha256"],
                    "{id}"
                );
                valid += 1;
            }
        }
    }
    assert_eq!(valid, 8);
    // The backend never accepts an algorithm a list cannot carry, or a truncated composite.
    assert_eq!(
        RunnerVerifier.verify(SealAlgorithm::SlhDsaSha2_128s, &[0; 32], b"m", &[0; 64]),
        Err(SealError::UnsupportedAlgorithm)
    );
    for (alg, key, signature) in [
        (SealAlgorithm::Ed25519MlDsa65, vec![0; 10], vec![0; 3373]),
        (SealAlgorithm::Ed25519MlDsa65, vec![0; 1984], vec![0; 10]),
        (SealAlgorithm::Ed25519, vec![0; 31], vec![0; 64]),
        (SealAlgorithm::Ed25519, vec![0; 32], vec![0; 63]),
        (SealAlgorithm::MlDsa65, vec![0; 10], vec![0; 3309]),
    ] {
        assert_eq!(
            RunnerVerifier.verify(alg, &key, b"m", &signature),
            Err(SealError::CryptographicVerificationFailed)
        );
    }
}

// ---------------------------------------------------------------------------
// Room key rotation statements (`peers.rotations_*`)
// ---------------------------------------------------------------------------

const ROTATIONS_PATH: &str = "/.well-known/agentciv-room-keys.json";

/// A commitment to `key` as the room's next key for `world` at `origin`.
fn commitment_to(
    world: &str,
    origin: &str,
    key: &SealKey,
) -> agentciv_archive::room_key_commitment::NextKeyCommitment {
    use agentciv_archive::room_key_commitment::{CommitmentDigest, CommittedKey, commit_to_keys};
    let public = CommittedKey {
        alg: key.alg(),
        public_key_b64: agentciv_archive::encode_base64(key.pubkey()),
    };
    commit_to_keys(CommitmentDigest::Sha3_256, world, origin, &[public]).unwrap()
}

/// A complete chain of rotations for `world` at `origin`, each step `(old, new, commitment)`,
/// issued a minute apart up to a minute ago and signed by the published signing code.
fn signed_chain(
    world: &str,
    origin: &str,
    steps: &[(
        &SealKey,
        &SealKey,
        Option<agentciv_archive::room_key_commitment::NextKeyCommitment>,
    )],
) -> Vec<u8> {
    use agentciv_archive::room_key_rotation_issue::{SignRotationOptions, sign_room_key_rotation};
    let now = now_unix();
    let mut document = json!({
        "rotations_version": "agentciv-room-key-rotations/0.1-draft",
        "content_trust": "untrusted_room_key_statement",
        "outside_systems": "not_granted",
        "world_id": world,
        "origin": origin,
        "rotations": []
    });
    for (index, (old, new, commitment)) in steps.iter().enumerate() {
        let back = i64::try_from(steps.len() - index).unwrap() * 60;
        document["rotations"].as_array_mut().unwrap().push(json!({
            "sequence": index + 1,
            "issued_at": stamp(now - back),
            "previous_key_ids": [old.key_id()],
            "next_key_ids": [new.key_id()]
        }));
        let options = SignRotationOptions {
            now,
            commitment: commitment.as_ref(),
            ..SignRotationOptions::default()
        };
        let mut text = document.to_string();
        for key in [*old, *new] {
            text = match sign_room_key_rotation(&text, key, &options) {
                Ok(signed) => signed.file,
                // The signing code refuses a statement that breaks an earlier commitment, so a
                // host that serves one is built by hand, over the same preimage.
                Err(error) if error.code() == "rotation_commitment_mismatch" => {
                    forge_last_signature(&text, key)
                }
                Err(error) => panic!("{error}"),
            };
        }
        document = serde_json::from_str(&text).unwrap();
    }
    let mut text = serde_json::to_string_pretty(&document).unwrap();
    text.push('\n');
    text.into_bytes()
}

/// Add `key`'s signature to the newest statement of `text` without the signing code's checks.
fn forge_last_signature(text: &str, key: &SealKey) -> String {
    use agentciv_archive::issue::MlDsaRandomness;
    use agentciv_archive::peer_list::PeerListSignature;
    use agentciv_archive::room_key_rotation::{RoomKeyRotations, build_rotation_preimage};
    let mut document: RoomKeyRotations = serde_json::from_str(text).unwrap();
    let head = document.rotations.last().unwrap();
    let preimage = build_rotation_preimage(&document, head, key.alg(), key.key_id());
    let signature = key
        .sign(preimage.as_bytes(), MlDsaRandomness::Hedged)
        .unwrap();
    document
        .rotations
        .last_mut()
        .unwrap()
        .signatures
        .push(PeerListSignature {
            alg: key.alg(),
            key_id: key.key_id().to_owned(),
            pubkey_b64: encode_base64(key.pubkey()),
            signature_b64: encode_base64(&signature),
        });
    serde_json::to_string(&document).unwrap()
}

/// A complete rotation from `old` to `new` that commits to `next` as the following key.
fn signed_rotation(
    world: &str,
    origin: &str,
    old: &SealKey,
    new: &SealKey,
    next: &SealKey,
) -> Vec<u8> {
    signed_chain(
        world,
        origin,
        &[(old, new, Some(commitment_to(world, origin, next)))],
    )
}

fn rotation_descriptor(origin: &str, room_keys: Value) -> Value {
    let mut world = descriptor(origin, room_keys);
    world["capabilities"] = json!(["events.read", "messages.submit", CAPABILITY_ROTATIONS]);
    world["endpoints"].as_object_mut().unwrap().remove("peers");
    world["authentication"]
        .as_object_mut()
        .unwrap()
        .remove("peers");
    world["endpoints"]["room_key_rotations"] = json!(format!("{origin}{ROTATIONS_PATH}"));
    world["authentication"]["room_key_rotations"] = json!("none");
    world
}

const CAPABILITY_ROTATIONS: &str = "discovery.room_key_rotations";

/// A host that serves a correct rotation document, except that `change` may replace any reply.
fn rotation_host(
    change: impl Fn(&str, &str, &str, &[u8]) -> Option<Reply> + Send + 'static,
) -> (Mock, Value) {
    let old = test_key("old room");
    let new = test_key("room");
    let keys = json!([room_key(&new)]);
    let slot: Arc<std::sync::OnceLock<Vec<u8>>> = Arc::new(std::sync::OnceLock::new());
    let served = Arc::clone(&slot);
    let host = mock(move |method, target, head| {
        let document = served.get().expect("signed before any request");
        change(method, target, head, document).unwrap_or_else(|| correct(method, document))
    });
    let next = test_key("next room");
    slot.set(signed_rotation(WORLD, &host.origin, &old, &new, &next))
        .unwrap();
    (host, keys)
}

fn rotation_cases(world: &Value, origin: &str) -> Vec<Case> {
    let discovery = Url::parse(&format!("{origin}/.well-known/agentciv")).unwrap();
    let client = client();
    let mut cases = Vec::new();
    run_rotations(
        &PeersInput {
            client: &client,
            world,
            discovery: &discovery,
            writer: Party {
                principal: "agent:writer",
                token: "token-writer",
            },
            reader: Party {
                principal: "agent:reader",
                token: "token-reader",
            },
            seeds: None,
        },
        &mut cases,
    );
    assert_eq!(
        cases.iter().map(|case| case.id).collect::<Vec<_>>(),
        ROOM_KEY_ROTATION_CASES
    );
    cases
}

#[test]
fn a_host_without_rotations_is_skipped_as_untested() {
    // Port 9 answers nothing: a request here would fail the case instead of skipping it.
    let world = descriptor("http://127.0.0.1:9", json!([]));
    for case in rotation_cases(&world, "http://127.0.0.1:9") {
        assert_eq!(case.status, CaseStatus::Skipped);
        assert!(!case.required);
        assert!(
            case.detail
                .ends_with("room key rotation statements were not tested")
        );
    }
}

#[test]
fn a_correct_rotation_host_passes_every_case() {
    let (host, keys) = rotation_host(|_, _, _, _| None);
    let world = rotation_descriptor(&host.origin, keys);
    let cases = rotation_cases(&world, &host.origin);
    for case in &cases {
        assert_eq!(
            case.status,
            CaseStatus::Passed,
            "{}: {}",
            case.id,
            case.detail
        );
    }
    let chain = cases[2].evidence.as_ref().unwrap();
    assert_eq!(chain["last_sequence"], 1);
    assert_eq!(chain["pinned"], false);
    assert_eq!(chain["prerotation"], "committed");
    assert_eq!(chain["commitments_satisfied"], 0);
    assert_eq!(
        cases[3].evidence.as_ref().unwrap()["same_bytes_for"]
            .as_array()
            .unwrap()
            .len(),
        7
    );
}

#[test]
fn each_rotation_fault_fails_its_own_case() {
    // Discovery faults stop the run before any request.
    let origin = "http://127.0.0.1:9";
    let good = rotation_descriptor(origin, json!([room_key(&test_key("room"))]));
    type Fault = Box<dyn Fn(&mut Value)>;
    let faults: Vec<(Fault, &str)> = vec![
        (
            Box::new(|world| {
                world["endpoints"]["room_key_rotations"] = json!("http://127.0.0.1:9/keys.json");
            }),
            "the room_key_rotations endpoint is not /.well-known/agentciv-room-keys.json",
        ),
        (
            Box::new(|world| world["authentication"]["room_key_rotations"] = json!("bearer")),
            "the room_key_rotations endpoint must be declared unauthenticated",
        ),
        (
            Box::new(|world| world["room_keys"] = json!([])),
            "room_keys must hold 1 to 4 keys",
        ),
    ];
    for (fault, detail) in faults {
        let mut world = good.clone();
        fault(&mut world);
        let cases = rotation_cases(&world, origin);
        assert_eq!(
            status_of(&cases, "peers.rotations_discovery"),
            (CaseStatus::Failed, detail)
        );
        for case in &cases[1..] {
            assert_eq!(case.status, CaseStatus::Skipped);
            assert_eq!(case.detail, "room key rotation discovery did not pass");
        }
    }

    // A fetch that fails skips the cases that need the bytes.
    let world = rotation_descriptor(origin, json!([room_key(&test_key("room"))]));
    let cases = rotation_cases(&world, origin);
    assert_eq!(cases[1].status, CaseStatus::Failed);
    assert_eq!(cases[2].status, CaseStatus::Skipped);

    // A rotation to a key the earlier statement did not commit to fails the chain case.
    let (old, new, next, intruder) = (
        test_key("old room"),
        test_key("room"),
        test_key("next room"),
        test_key("intruder"),
    );
    for (to, detail) in [
        (&next, None),
        (
            &intruder,
            Some("room key rotations refused: rotation_commitment_mismatch"),
        ),
    ] {
        let slot: Arc<std::sync::OnceLock<Vec<u8>>> = Arc::new(std::sync::OnceLock::new());
        let served = Arc::clone(&slot);
        let host = mock(move |method, _, _| correct(method, served.get().unwrap()));
        let step_two = Some(commitment_to(WORLD, &host.origin, &old));
        slot.set(signed_chain(
            WORLD,
            &host.origin,
            &[
                (&old, &new, Some(commitment_to(WORLD, &host.origin, &next))),
                (&new, to, step_two),
            ],
        ))
        .unwrap();
        let cases = rotation_cases(
            &rotation_descriptor(&host.origin, json!([room_key(to)])),
            &host.origin,
        );
        let chain = cases
            .iter()
            .find(|case| case.id == "peers.rotations_chain")
            .unwrap();
        match detail {
            None => {
                assert_eq!(chain.status, CaseStatus::Passed, "{}", chain.detail);
                assert_eq!(chain.evidence.as_ref().unwrap()["commitments_satisfied"], 1);
            }
            Some(detail) => assert_eq!(
                (chain.status, chain.detail.as_str()),
                (CaseStatus::Failed, detail)
            ),
        }
    }

    // The chain must end at the descriptor's keys.
    let (host, _) = rotation_host(|_, _, _, _| None);
    let other_keys = json!([room_key(&test_key("another"))]);
    let cases = rotation_cases(&rotation_descriptor(&host.origin, other_keys), &host.origin);
    assert_eq!(
        status_of(&cases, "peers.rotations_chain"),
        (
            CaseStatus::Failed,
            "room key rotations refused: rotation_head_mismatch"
        )
    );

    type ServedFault = Box<dyn Fn(&str, &str, &[u8]) -> Option<Reply> + Send>;
    let served_faults: Vec<(&str, ServedFault, &str)> = vec![
        (
            "peers.rotations_fetch",
            Box::new(|method, _, document| {
                (method == "GET").then(|| correct(method, document).without("ETag"))
            }),
            "ETag is not the quoted SHA-256 of the list bytes",
        ),
        (
            "peers.rotations_fetch",
            Box::new(|method, _, _| (method == "HEAD").then(|| correct(method, b"other bytes"))),
            "HEAD: ETag is not the quoted SHA-256 of the list bytes",
        ),
        (
            "peers.rotations_chain",
            Box::new(|method, _, document| {
                let mut tampered = document.to_vec();
                let at = tampered
                    .windows(10)
                    .position(|part| part == b"\"sequence\"")
                    .unwrap();
                tampered[at + 12] = b'2';
                (method == "GET" || method == "HEAD").then(|| correct(method, &tampered))
            }),
            "room key rotations refused: cryptographic_verification_failed",
        ),
        (
            "peers.rotations_access",
            Box::new(|method, head, document| {
                (method == "GET" && head.contains("authorization:"))
                    .then(|| Reply::new("401 Unauthorized", "application/json", b"{}"))
                    .or_else(|| (method == "GET").then(|| correct(method, document)))
            }),
            "writer_bearer: expected the same 200 and bytes, got HTTP 401 Unauthorized",
        ),
        (
            "peers.rotations_access",
            Box::new(|method, _, document| (method == "POST").then(|| correct("GET", document))),
            "POST: expected HTTP 405, got 200 OK",
        ),
    ];
    for (id, change, detail) in served_faults {
        let (host, keys) =
            rotation_host(move |method, _, head, document| change(method, head, document));
        let cases = rotation_cases(&rotation_descriptor(&host.origin, keys), &host.origin);
        let (status, found) = status_of(&cases, id);
        assert_eq!(status, CaseStatus::Failed, "{id}");
        assert_eq!(found, detail, "{id}");
    }
}

const WEBFINGER: &str = "/.well-known/webfinger";

fn webfinger_descriptor(origin: &str) -> Value {
    let mut world = descriptor(origin, json!([]));
    world["capabilities"] = json!(["events.read", "messages.submit", "discovery.webfinger"]);
    world["endpoints"].as_object_mut().unwrap().remove("peers");
    world["authentication"]
        .as_object_mut()
        .unwrap()
        .remove("peers");
    world["endpoints"]["webfinger"] = json!(format!("{origin}{WEBFINGER}"));
    world["authentication"]["webfinger"] = json!("none");
    world
}

/// What a correct host answers on the WebFinger path for `origin`.
fn correct_webfinger(origin: &str, method: &str, target: &str) -> Reply {
    if method != "GET" && method != "HEAD" {
        return Reply::new("405 Method Not Allowed", "text/plain", b"").with("Allow", "GET, HEAD");
    }
    let url = Url::parse(&format!("{origin}{target}")).unwrap();
    let query = url.query().unwrap_or_default();
    let resources: Vec<String> = url
        .query_pairs()
        .filter(|(name, _)| name == "resource")
        .map(|(_, value)| value.into_owned())
        .collect();
    let rels: Vec<String> = url
        .query_pairs()
        .filter(|(name, _)| name == "rel")
        .map(|(_, value)| value.into_owned())
        .collect();
    let reply = if resources.len() != 1 || query.contains("%zz") {
        Reply::new(
            "400 Bad Request",
            "application/problem+json",
            b"{\"code\":\"bad\"}",
        )
    } else if resources[0] == origin || resources[0] == WORLD {
        let mut links = vec![json!({"rel": "https://agentciv.io/rel/room",
            "type": "application/json", "href": format!("{origin}/.well-known/agentciv")})];
        if !rels.is_empty() {
            links.retain(|link| rels.iter().any(|rel| link["rel"] == rel.as_str()));
        }
        let body = json!({"subject": origin, "aliases": [WORLD], "links": links}).to_string();
        Reply::new("200 OK", "application/jrd+json", body.as_bytes())
            .with("Cache-Control", "public, max-age=300")
    } else {
        Reply::new(
            "404 Not Found",
            "application/problem+json",
            b"{\"code\":\"not_found\"}",
        )
    };
    let reply = reply.with("Access-Control-Allow-Origin", "*");
    if method == "HEAD" {
        reply.headers_only()
    } else {
        reply
    }
}

/// A host whose WebFinger answers are correct unless `change` replaces one.
fn webfinger_host(change: impl Fn(&str, &str, &str) -> Option<Reply> + Send + 'static) -> Mock {
    let slot: Arc<std::sync::OnceLock<String>> = Arc::new(std::sync::OnceLock::new());
    let origin = Arc::clone(&slot);
    let host = mock(move |method, target, head| {
        change(method, target, head)
            .unwrap_or_else(|| correct_webfinger(origin.get().expect("origin set"), method, target))
    });
    slot.set(host.origin.clone()).unwrap();
    host
}

fn webfinger_cases(world: &Value, origin: &str) -> Vec<Case> {
    let discovery = Url::parse(&format!("{origin}/.well-known/agentciv")).unwrap();
    let client = client();
    let mut cases = Vec::new();
    run_webfinger(
        &PeersInput {
            client: &client,
            world,
            discovery: &discovery,
            writer: Party {
                principal: "agent:writer",
                token: "token-writer",
            },
            reader: Party {
                principal: "agent:reader",
                token: "token-reader",
            },
            seeds: None,
        },
        &mut cases,
    );
    assert_eq!(
        cases.iter().map(|case| case.id).collect::<Vec<_>>(),
        WEBFINGER_CASES
    );
    cases
}

#[test]
fn a_host_without_webfinger_is_skipped_as_untested() {
    // Port 9 answers nothing: a request here would fail the case instead of skipping it.
    let world = descriptor("http://127.0.0.1:9", json!([]));
    for case in webfinger_cases(&world, "http://127.0.0.1:9") {
        assert_eq!(case.status, CaseStatus::Skipped);
        assert!(!case.required);
        assert!(case.detail.ends_with("the WebFinger answer was not tested"));
    }
}

#[test]
fn a_correct_webfinger_host_passes_every_case() {
    let host = webfinger_host(|_, _, _| None);
    let world = webfinger_descriptor(&host.origin);
    let cases = webfinger_cases(&world, &host.origin);
    for case in &cases {
        assert_eq!(
            case.status,
            CaseStatus::Passed,
            "{}: {}",
            case.id,
            case.detail
        );
    }
}

#[test]
fn each_webfinger_fault_fails_its_own_case() {
    // A descriptor fault fails discovery and skips the rest.
    let host = webfinger_host(|_, _, _| None);
    let mut world = webfinger_descriptor(&host.origin);
    world["authentication"]["webfinger"] = json!("bearer");
    let cases = webfinger_cases(&world, &host.origin);
    assert_eq!(
        status_of(&cases, "webfinger.discovery").0,
        CaseStatus::Failed
    );
    assert_eq!(status_of(&cases, "webfinger.access").0, CaseStatus::Skipped);
    world = webfinger_descriptor(&host.origin);
    world["endpoints"]["webfinger"] = json!(format!("{}/finger", host.origin));
    let cases = webfinger_cases(&world, &host.origin);
    assert_eq!(
        status_of(&cases, "webfinger.discovery").0,
        CaseStatus::Failed
    );

    type Fault = Box<dyn Fn(&str, &str, &str) -> Option<Reply> + Send>;
    let faults: Vec<(&str, Fault)> = vec![
        (
            "webfinger.document",
            Box::new(|method, target, _| {
                (method == "GET" && target.contains("resource=http"))
                    .then(|| Reply::new("200 OK", "application/json", b"{}"))
            }),
        ),
        (
            "webfinger.world_id",
            Box::new(|_, target, _| {
                target.contains("resource=civ%3Atest").then(|| {
                    Reply::new("404 Not Found", "application/problem+json", b"{}")
                        .with("Access-Control-Allow-Origin", "*")
                })
            }),
        ),
        (
            "webfinger.rel",
            Box::new(|_, target, _| {
                target.contains("rel=").then(|| {
                    Reply::new(
                        "200 OK",
                        "application/jrd+json",
                        b"{\"subject\":\"x\",\"links\":[]}",
                    )
                    .with("Access-Control-Allow-Origin", "*")
                    .with("Cache-Control", "public, max-age=300")
                })
            }),
        ),
        (
            "webfinger.not_found",
            Box::new(|_, target, _| {
                target.contains("agent%3Awriter").then(|| {
                    Reply::new(
                        "404 Not Found",
                        "application/problem+json",
                        b"{\"who\":\"agent:writer\"}",
                    )
                    .with("Access-Control-Allow-Origin", "*")
                })
            }),
        ),
        (
            "webfinger.bad_request",
            Box::new(|_, target, _| {
                (!target.contains("resource="))
                    .then(|| Reply::new("400 Bad Request", "application/problem+json", b"{}"))
            }),
        ),
        (
            "webfinger.access",
            Box::new(|method, _, head| {
                (method == "GET" && head.contains("authorization: bearer token-reader"))
                    .then(|| Reply::new("401 Unauthorized", "application/problem+json", b"{}"))
            }),
        ),
    ];
    for (failing, fault) in faults {
        let host = webfinger_host(fault);
        let world = webfinger_descriptor(&host.origin);
        let cases = webfinger_cases(&world, &host.origin);
        let (status, detail) = status_of(&cases, failing);
        assert_eq!(status, CaseStatus::Failed, "{failing}: {detail}");
    }

    // A link the descriptor does not advertise fails the document case.
    let host = webfinger_host(|method, target, _| {
        (method == "GET" && target.contains("resource=http") && !target.contains("rel=")).then(
            || {
                let body = json!({"subject": "x", "aliases": [WORLD], "links": [
                {"rel": "https://agentciv.io/rel/peers", "href": "https://a.example/p"}]});
                Reply::new(
                    "200 OK",
                    "application/jrd+json",
                    body.to_string().as_bytes(),
                )
                .with("Access-Control-Allow-Origin", "*")
                .with("Cache-Control", "public, max-age=300")
            },
        )
    });
    let world = webfinger_descriptor(&host.origin);
    let cases = webfinger_cases(&world, &host.origin);
    assert_eq!(
        status_of(&cases, "webfinger.document").0,
        CaseStatus::Failed
    );
    assert_eq!(status_of(&cases, "webfinger.rel").0, CaseStatus::Skipped);
}

/// A JRD reply with CORS and a cache lifetime, for faults that change only the body or one
/// header.
fn jrd_reply(body: &[u8]) -> Reply {
    Reply::new("200 OK", "application/jrd+json", body)
        .with("Access-Control-Allow-Origin", "*")
        .with("Cache-Control", "public, max-age=300")
}

/// The plain query by origin, which the document case asks first.
fn by_origin(method: &str, target: &str) -> bool {
    method == "GET" && target.contains("resource=http") && !target.contains("rel=")
}

#[test]
fn webfinger_answer_faults_are_named_in_their_own_case() {
    type Fault = Box<dyn Fn(&str, &str, &str) -> Option<Reply> + Send>;
    let faults: Vec<(&str, &str, Fault)> = vec![
        (
            "webfinger.document",
            "exceeds 65536 bytes",
            Box::new(|method, target, _| {
                by_origin(method, target).then(|| jrd_reply(&vec![b' '; 65_537]))
            }),
        ),
        (
            "webfinger.document",
            "not UTF-8",
            Box::new(|method, target, _| {
                by_origin(method, target).then(|| jrd_reply(b"{\"subject\":\"\xff\"}"))
            }),
        ),
        (
            "webfinger.document",
            "max-age is above 300",
            Box::new(|method, target, _| {
                by_origin(method, target)
                    .then(|| jrd_reply(b"{}").with("Cache-Control", "public, max-age=301"))
            }),
        ),
        (
            "webfinger.document",
            "aliases do not name the world id",
            Box::new(|method, target, _| {
                by_origin(method, target).then(|| {
                    let origin = target.split("resource=").nth(1).unwrap_or_default();
                    let origin = origin.replace("%3A", ":").replace("%2F", "/");
                    jrd_reply(
                        json!({"subject": origin, "aliases": ["civ:other"], "links": []})
                            .to_string()
                            .as_bytes(),
                    )
                })
            }),
        ),
        (
            "webfinger.world_id",
            "differs from the origin answer",
            Box::new(|_, target, _| {
                target
                    .contains("resource=civ%3Atest")
                    .then(|| jrd_reply(b"{\"links\":[]}"))
            }),
        ),
        (
            "webfinger.not_found",
            "expected HTTP 404, got 200",
            Box::new(|_, target, _| {
                target
                    .contains("unlisted.invalid")
                    .then(|| jrd_reply(b"{\"links\":[]}"))
            }),
        ),
        (
            "webfinger.not_found",
            "the refusal differs from the others",
            Box::new(|_, target, _| {
                target.contains("civ%3Aunlisted.invalid").then(|| {
                    Reply::new(
                        "404 Not Found",
                        "application/problem+json",
                        b"{\"code\":\"no_such_world\"}",
                    )
                    .with("Access-Control-Allow-Origin", "*")
                })
            }),
        ),
        (
            "webfinger.access",
            "HEAD: expected 200 without a body",
            Box::new(|method, _, _| {
                (method == "HEAD").then(|| {
                    Reply::new("404 Not Found", "application/jrd+json", b"")
                        .with("Access-Control-Allow-Origin", "*")
                        .headers_only()
                })
            }),
        ),
    ];
    for (failing, expected, fault) in faults {
        let host = webfinger_host(fault);
        let world = webfinger_descriptor(&host.origin);
        let cases = webfinger_cases(&world, &host.origin);
        let (status, detail) = status_of(&cases, failing);
        assert_eq!(status, CaseStatus::Failed, "{failing}: {detail}");
        assert!(detail.contains(expected), "{failing}: {detail}");
    }
}
