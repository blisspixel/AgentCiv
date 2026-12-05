//! `discovery.peers` over HTTP: descriptor fields, exact bytes with and without credentials,
//! caching headers, methods, expiry while running, and every startup refusal.
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering};

use reqwest::Method;
use reqwest::header::AUTHORIZATION;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tempfile::tempdir;

use crate::peers::tests::{
    ISSUED_AT, NOT_AFTER, NOW, room_key, seconds, sign, test_key, unsigned, vector_list,
    vector_room_key,
};
use crate::peers::{Clock, DiscoveryConfig, PEERS_PATH, ReferralPreference, RoomKey};
use crate::signature::{SignatureAlg, b64_encode};
use crate::tests::{body_json, client, config};
use crate::{HostConfig, HostError, Visibility, load_config, start_host};

const VECTOR_WORLD: &str = "civ:example-commons.01";
const VECTOR_ORIGIN: &str = "https://commons.example.org";

/// A clock the test can move.
fn movable(now: &str) -> (Clock, Arc<AtomicI64>) {
    let time = Arc::new(AtomicI64::new(seconds(now)));
    let reader = Arc::clone(&time);
    (Arc::new(move || reader.load(Ordering::SeqCst)), time)
}

/// A host configured as the vector file's publisher, serving `list` with `room_keys`.
fn settings(directory: &Path, list: &[u8], room_keys: Vec<RoomKey>) -> HostConfig {
    let path = directory.join("peers.json");
    std::fs::write(&path, list).unwrap();
    let mut settings = config(directory, Visibility::SenderOnly);
    settings.world_id = VECTOR_WORLD.to_owned();
    settings.public_origin = Some(VECTOR_ORIGIN.to_owned());
    settings.discovery = DiscoveryConfig {
        peers_path: Some(path),
        room_keys,
        referral_preference: Some(ReferralPreference::ListingWelcome),
        room_key_rotations_path: None,
        webfinger: false,
    };
    settings
}

fn sha256(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn base_of(host: &crate::TestHost) -> String {
    host.discovery
        .trim_end_matches("/.well-known/agentciv")
        .to_owned()
}

fn descriptor(base: &str) -> Value {
    body_json(
        client()
            .get(format!("{base}/.well-known/agentciv"))
            .send()
            .unwrap(),
    )
}

fn assert_world_schema(descriptor: &Value) {
    let schema: Value =
        serde_json::from_str(include_str!("../../../schemas/world.schema.json")).unwrap();
    let validator = jsonschema::validator_for(&schema).unwrap();
    assert!(validator.is_valid(descriptor), "{descriptor}");
}

async fn refused(settings: HostConfig, now: &str) -> String {
    match start_host(settings, &[], movable(now).0).await {
        Err(HostError::Config(detail)) => detail,
        Err(other) => panic!("unexpected error: {other}"),
        Ok(_) => panic!("the host started"),
    }
}

#[tokio::test]
async fn a_signed_list_is_served_byte_for_byte_whatever_the_request_carries() {
    let directory = tempdir().unwrap();
    // The recorded hybrid vector, in the valid fixture's exact file form.
    let list = format!("{}\n", vector_list("valid-composite")).into_bytes();
    let room = vector_room_key("room_a");
    let (clock, time) = movable(NOW);
    let host = start_host(
        settings(directory.path(), &list, vec![room.clone()]),
        &[],
        clock,
    )
    .await
    .unwrap();
    let base = base_of(&host);
    tokio::task::spawn_blocking(move || {
        let found = descriptor(&base);
        assert_world_schema(&found);
        assert!(
            found["capabilities"]
                .as_array()
                .unwrap()
                .contains(&json!("discovery.peers"))
        );
        assert_eq!(
            found["endpoints"]["peers"],
            format!("{VECTOR_ORIGIN}{PEERS_PATH}")
        );
        assert_eq!(found["authentication"]["peers"], "none");
        assert_eq!(
            found["room_keys"],
            json!([{"alg": "ed25519+ml-dsa-65", "key_id": room.key_id(),
                "public_key_b64": b64_encode(&room.public_key)}])
        );
        assert_eq!(found["referral_preference"], "listing_welcome");

        let url = format!("{base}{PEERS_PATH}");
        let etag = format!("\"{}\"", sha256(&list));
        let requests = [
            client().get(&url),
            client()
                .get(&url)
                .header(AUTHORIZATION, "Bearer token-writer"),
            client()
                .get(&url)
                .header(AUTHORIZATION, "Bearer token-reader"),
            client().get(&url).header(AUTHORIZATION, "Bearer wrong"),
            client()
                .get(&url)
                .header("x-agentciv-key-id", "0".repeat(64))
                .header("x-agentciv-sig", "AAAA"),
            client().get(format!("{url}?after=1&x=y")),
        ];
        for request in requests {
            let response = request.send().unwrap();
            assert_eq!(response.status(), 200);
            assert_eq!(response.headers()["content-type"], "application/json");
            assert_eq!(response.headers()["etag"], etag.as_str());
            assert_eq!(response.headers()["cache-control"], "public, max-age=3600");
            assert!(response.headers().get("www-authenticate").is_none());
            assert_eq!(response.bytes().unwrap().as_ref(), list.as_slice());
        }
        let head = client().head(&url).send().unwrap();
        assert_eq!(head.status(), 200);
        assert_eq!(head.headers()["etag"], etag.as_str());
        assert_eq!(head.headers()["cache-control"], "public, max-age=3600");
        assert!(head.bytes().unwrap().is_empty());
        for method in [Method::POST, Method::PUT, Method::DELETE, Method::PATCH] {
            let response = client()
                .request(method.clone(), &url)
                .header(AUTHORIZATION, "Bearer token-writer")
                .body("{}")
                .send()
                .unwrap();
            assert_eq!(response.status(), 405, "{method}");
            let allow = response.headers()["allow"].to_str().unwrap().to_owned();
            assert!(allow.contains("GET") && allow.contains("HEAD"), "{allow}");
            assert!(!allow.contains("POST"), "{allow}");
        }

        // The cache lifetime shrinks to the time left and never passes `not_after`.
        let not_after = seconds(NOT_AFTER);
        for (now, max_age) in [
            (not_after - 3601, 3600),
            (not_after - 100, 100),
            (not_after, 0),
        ] {
            time.store(now, Ordering::SeqCst);
            let response = client().get(&url).send().unwrap();
            assert_eq!(response.status(), 200);
            assert_eq!(
                response.headers()["cache-control"],
                format!("public, max-age={max_age}").as_str()
            );
        }

        // One second later the list is expired: not served, not advertised.
        time.store(not_after + 1, Ordering::SeqCst);
        for request in [client().get(&url), client().head(&url)] {
            let response = request.send().unwrap();
            assert_eq!(response.status(), 404);
            assert_eq!(response.headers()["cache-control"], "no-store");
            assert!(response.headers().get("etag").is_none());
        }
        assert_eq!(
            body_json(client().get(&url).send().unwrap())["code"],
            "not_found"
        );
        let found = descriptor(&base);
        assert_world_schema(&found);
        assert!(
            !found["capabilities"]
                .as_array()
                .unwrap()
                .contains(&json!("discovery.peers"))
        );
        assert!(found["endpoints"].get("peers").is_none());
        assert!(found["authentication"].get("peers").is_none());
        // The room's keys and preference are its own statements and stay.
        assert_eq!(found["room_keys"][0]["key_id"], room.key_id());
        assert_eq!(found["referral_preference"], "listing_welcome");
        assert_eq!(
            client().post(&url).send().unwrap().status(),
            405,
            "methods do not depend on the list"
        );
    })
    .await
    .unwrap();
    drop(host);
}

#[tokio::test]
async fn a_host_without_discovery_settings_publishes_none_of_it() {
    let directory = tempdir().unwrap();
    let host = start_host(
        config(directory.path(), Visibility::SenderOnly),
        &[],
        movable(NOW).0,
    )
    .await
    .unwrap();
    let base = base_of(&host);
    tokio::task::spawn_blocking(move || {
        let found = descriptor(&base);
        assert_world_schema(&found);
        for member in ["room_keys", "referral_preference"] {
            assert!(found.get(member).is_none(), "{member}");
        }
        assert!(found["endpoints"].get("peers").is_none());
        assert!(
            !found["capabilities"]
                .as_array()
                .unwrap()
                .contains(&json!("discovery.peers"))
        );
        let response = client().get(format!("{base}{PEERS_PATH}")).send().unwrap();
        assert_eq!(response.status(), 404);
        assert_eq!(body_json(response)["code"], "not_found");
    })
    .await
    .unwrap();
    drop(host);
}

#[tokio::test]
async fn room_keys_and_a_preference_stand_without_a_list() {
    let directory = tempdir().unwrap();
    let mut settings = config(directory.path(), Visibility::SenderOnly);
    let key = room_key(&test_key("room"));
    settings.discovery = DiscoveryConfig {
        peers_path: None,
        room_keys: vec![key.clone()],
        referral_preference: Some(ReferralPreference::NotWanted),
        room_key_rotations_path: None,
        webfinger: false,
    };
    let host = start_host(settings, &[], movable(NOW).0).await.unwrap();
    let base = base_of(&host);
    tokio::task::spawn_blocking(move || {
        let found = descriptor(&base);
        assert_world_schema(&found);
        assert_eq!(found["room_keys"], json!([key.descriptor()]));
        assert_eq!(found["referral_preference"], "not_wanted");
        assert!(found["endpoints"].get("peers").is_none());
        assert_eq!(
            client()
                .get(format!("{base}{PEERS_PATH}"))
                .send()
                .unwrap()
                .status(),
            404
        );
    })
    .await
    .unwrap();
    drop(host);
}

#[tokio::test]
async fn a_list_that_fails_any_check_stops_startup_with_a_fixed_diagnostic() {
    let directory = tempdir().unwrap();
    let dir = directory.path();
    let key = test_key("room");
    let keys = || vec![room_key(&key)];
    let own = || unsigned(VECTOR_WORLD, VECTOR_ORIGIN);
    let bytes = |list: Value| list.to_string().into_bytes();
    let good = bytes(sign(own(), &[&key]));

    // The same list starts when nothing is wrong.
    let host = start_host(settings(dir, &good, keys()), &[], movable(NOW).0).await;
    drop(host.unwrap());

    let expired = refused(settings(dir, &good, keys()), "2026-12-08T00:00:01Z").await;
    assert_eq!(expired, "peer list refused: expired");
    let early = refused(settings(dir, &good, keys()), "2026-11-30T23:54:59Z").await;
    assert_eq!(early, "peer list refused: not_yet_valid");

    let cases: Vec<(Vec<u8>, Vec<RoomKey>, &str)> = vec![
        (
            bytes(sign(unsigned("civ:elsewhere", VECTOR_ORIGIN), &[&key])),
            keys(),
            "publisher_world_mismatch",
        ),
        (
            bytes(sign(
                unsigned(VECTOR_WORLD, "https://other.example.org"),
                &[&key],
            )),
            keys(),
            "publisher_mismatch",
        ),
        (
            bytes(sign(own(), &[&test_key("not the room")])),
            keys(),
            "untrusted_signer",
        ),
        (
            format!("{}\n", vector_list("entry-tampered")).into_bytes(),
            vec![vector_room_key("room_c")],
            "cryptographic_verification_failed",
        ),
        (
            format!("{}\n", vector_list("composite-ml-dsa-component-flipped")).into_bytes(),
            vec![vector_room_key("room_a")],
            "cryptographic_verification_failed",
        ),
        (
            {
                let mut list = own();
                list["entries"] = Value::Array(
                    (0..33)
                        .map(|index| {
                            let mut entry = own()["entries"][0].clone();
                            entry["peer_origin"] = json!(format!("https://r{index}.example.net"));
                            entry["discovery_url"] =
                                json!(format!("https://r{index}.example.net/d"));
                            entry
                        })
                        .collect(),
                );
                bytes(sign(list, &[&key]))
            },
            keys(),
            "invalid_peer_list_schema",
        ),
        (
            [good.clone(), vec![b' '; 131_072]].concat(),
            keys(),
            "peer_list_too_large",
        ),
        (b"not json".to_vec(), keys(), "invalid_json"),
    ];
    for (list, room_keys, code) in cases {
        assert_eq!(
            refused(settings(dir, &list, room_keys), NOW).await,
            format!("peer list refused: {code}"),
        );
    }

    // Without a configured public origin the host is its loopback origin, which this list
    // does not name.
    let mut loopback = settings(dir, &good, keys());
    loopback.public_origin = None;
    assert_eq!(
        refused(loopback, NOW).await,
        "peer list refused: publisher_mismatch"
    );

    let mut missing = settings(dir, &good, keys());
    missing.discovery.peers_path = Some(dir.join("absent.json"));
    assert_eq!(
        refused(missing, NOW).await,
        "peer list file could not be read"
    );
    assert_eq!(
        refused(settings(dir, &good, Vec::new()), NOW).await,
        "a peer list needs at least one room key"
    );

    // A list signed with an algorithm whose startup self-test failed is not relied on.
    let failed = start_host(
        settings(dir, &good, keys()),
        &[SignatureAlg::Ed25519],
        movable(NOW).0,
    )
    .await;
    assert!(matches!(
        failed,
        Err(HostError::Config(detail)) if detail == "peer list refused: unsupported_algorithm"
    ));
    assert!(seconds(ISSUED_AT) < seconds(NOW));
}

#[test]
fn configuration_file_reads_the_discovery_settings() {
    let directory = tempdir().unwrap();
    let path = directory.path().join("host.json");
    let key = room_key(&test_key("room"));
    let mut file = json!({"world_id":"civ:x","title":"X","database_path":"x.sqlite",
        "listen":"127.0.0.1:0","visibility":"members","retention_seconds":60,
        "max_payload_bytes":1024,
        "credentials":[{"principal":"agent:a","token":"t","read":true,"write":true}]});
    let load = |file: &Value| {
        std::fs::write(&path, file.to_string()).unwrap();
        load_config(&path)
    };
    let detail = |file: &Value| match load(file) {
        Err(HostError::Config(detail)) => detail,
        _ => panic!("configuration was accepted"),
    };
    let plain = load(&file).unwrap().discovery;
    assert!(plain.peers_path.is_none() && plain.room_keys.is_empty());
    assert!(plain.referral_preference.is_none());

    file["peers_path"] = json!("peers.json");
    assert_eq!(detail(&file), "a peer list needs at least one room key");
    file["room_keys"] = json!([{"alg": "ed25519", "public_key_b64": b64_encode(&key.public_key)}]);
    file["referral_preference"] = json!("not_wanted");
    let loaded = load(&file).unwrap().discovery;
    assert_eq!(loaded.peers_path.unwrap(), Path::new("peers.json"));
    assert_eq!(loaded.room_keys, vec![key.clone()]);
    assert_eq!(
        loaded.referral_preference,
        Some(ReferralPreference::NotWanted)
    );

    file["referral_preference"] = json!("maybe");
    assert_eq!(
        detail(&file),
        "referral preference must be listing_welcome or not_wanted"
    );
    file["referral_preference"] = json!("listing_welcome");
    file["room_keys"][0]["alg"] = json!("rsa");
    assert_eq!(detail(&file), "room key algorithm is invalid");
    file["room_keys"][0]["alg"] = json!("ed25519");
    file["room_keys"][0]["public_key_b64"] = json!("not base64");
    assert_eq!(detail(&file), "room key is not canonical base64");
    file["room_keys"][0]["public_key_b64"] = json!(b64_encode(&[1; 31]));
    assert_eq!(
        detail(&file),
        "a room key does not decode for its algorithm"
    );
    let entry = json!({"alg": "ed25519", "public_key_b64": b64_encode(&key.public_key)});
    file["room_keys"] = json!([entry, entry]);
    assert_eq!(detail(&file), "a room key may be configured only once");
}

/// A loopback address whose port was free a moment ago. A served list names its own origin,
/// so the port has to be known before the list is signed.
fn reserved_listen() -> std::net::SocketAddr {
    std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
}

fn system_now() -> i64 {
    crate::peers::system_clock()()
}

/// A host on its own loopback origin serving a list signed a minute ago that stays valid for
/// `lifetime` more seconds on the system clock, with a signing key registered to the writer.
fn loopback_settings(directory: &Path, lifetime: i64) -> HostConfig {
    let listen = reserved_listen();
    let stamp = |seconds: i64| {
        agentciv_archive::timestamp::format_utc_seconds(seconds).expect("a four-digit year")
    };
    let now = system_now();
    let key = test_key("room");
    let mut list = unsigned("civ:local", &format!("http://{listen}"));
    list["issued_at"] = json!(stamp(now - 60));
    list["not_after"] = json!(stamp(now + lifetime));
    list["entries"][0]["consent"]["obtained_at"] = json!(stamp(now - 3600));
    let path = directory.join("peers.json");
    std::fs::write(&path, format!("{:#}\n", sign(list, &[&key]))).unwrap();
    // The room moved to its two current keys from an earlier one; the rotation is signed by
    // all three, as the contract requires.
    let rotations = directory.join("room-keys.json");
    let current = [key.clone(), test_key("next room key")];
    std::fs::write(
        &rotations,
        signed_rotation(
            &format!("http://{listen}"),
            &test_key("earlier room key"),
            &current,
            now - 60,
        ),
    )
    .unwrap();
    let mut settings = config(directory, Visibility::Members);
    settings.listen = listen;
    settings.discovery = DiscoveryConfig {
        peers_path: Some(path),
        room_keys: current.iter().map(room_key).collect(),
        referral_preference: Some(ReferralPreference::ListingWelcome),
        room_key_rotations_path: Some(rotations),
        webfinger: false,
    };
    settings.credentials.push(crate::Credential {
        principal: "agent:peer".to_owned(),
        token: Some("token-peer".to_owned()),
        read: true,
        write: true,
    });
    settings.signing_keys = vec![crate::signature::RegisteredKey {
        principal: "agent:abc123".to_owned(),
        alg: SignatureAlg::Ed25519,
        public_key: ed25519_dalek::SigningKey::from_bytes(&[7; 32])
            .verifying_key()
            .to_bytes()
            .to_vec(),
        not_after: None,
    }];
    settings
}

/// A complete rotation from `earlier` to `current` for `civ:local` at `origin`, signed by the
/// archive library's signing code with each test key.
fn signed_rotation(
    origin: &str,
    earlier: &ed25519_dalek::SigningKey,
    current: &[ed25519_dalek::SigningKey],
    issued_at: i64,
) -> String {
    use agentciv_archive::issue::SealKey;
    use agentciv_archive::room_key_rotation_issue::{SignRotationOptions, sign_room_key_rotation};
    use agentciv_archive::seal::SealAlgorithm;
    let seal_key = |key: &ed25519_dalek::SigningKey| {
        SealKey::from_private_key(
            SealAlgorithm::Ed25519,
            &key.to_bytes(),
            "2026-12-01T00:00:00Z",
        )
        .unwrap()
    };
    let earlier = seal_key(earlier);
    let current: Vec<SealKey> = current.iter().map(seal_key).collect();
    let mut text = json!({
        "rotations_version": "agentciv-room-key-rotations/0.1-draft",
        "content_trust": "untrusted_room_key_statement",
        "outside_systems": "not_granted",
        "world_id": "civ:local",
        "origin": origin,
        "rotations": [{
            "sequence": 1,
            "issued_at": agentciv_archive::timestamp::format_utc_seconds(issued_at).unwrap(),
            "previous_key_ids": [earlier.key_id()],
            "next_key_ids": current.iter().map(SealKey::key_id).collect::<Vec<_>>()
        }]
    })
    .to_string();
    let options = SignRotationOptions {
        now: issued_at + 60,
        ..SignRotationOptions::default()
    };
    for key in std::iter::once(&earlier).chain(&current) {
        text = sign_room_key_rotation(&text, key, &options).unwrap().file;
    }
    text
}

/// Start that host. Another process can take the reserved port before this one binds it, so a
/// failed bind signs a list for a fresh port and tries again.
fn start_loopback(
    runtime: &tokio::runtime::Runtime,
    directory: &Path,
    lifetime: i64,
) -> crate::TestHost {
    for _ in 0..8 {
        match runtime.block_on(crate::start_test_host(loopback_settings(
            directory, lifetime,
        ))) {
            Ok(host) => return host,
            Err(HostError::Bind(_)) => {}
            Err(other) => panic!("unexpected error: {other}"),
        }
    }
    panic!("no reserved loopback port could be bound");
}

#[test]
fn the_public_runner_passes_every_peers_case_against_this_host() {
    use agentciv_conformance::{
        CaseStatus, PEERS_CASES, ROOM_KEY_HISTORY_CASES, ROOM_KEY_ROTATION_CASES, SigningSeeds,
        run_extended_signed,
    };
    let directory = tempdir().unwrap();
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let host = start_loopback(&runtime, directory.path(), 7 * 86_400);
    let seeds = SigningSeeds::from_hex(&"07".repeat(32), None).unwrap();
    let report = run_extended_signed(
        &host.discovery,
        ("agent:abc123", "token-writer"),
        ("agent:reader", "token-reader"),
        Some(("agent:peer", "token-peer")),
        Some(&seeds),
    );
    drop(host);
    let peers: Vec<_> = report
        .cases
        .iter()
        .filter(|case| case.id.starts_with("peers."))
        .collect();
    assert_eq!(
        peers.iter().map(|case| case.id).collect::<Vec<_>>(),
        // The history case reads events beside `charter.history`, before the peer list cases.
        [
            ROOM_KEY_HISTORY_CASES.as_slice(),
            PEERS_CASES.as_slice(),
            ROOM_KEY_ROTATION_CASES.as_slice()
        ]
        .concat()
    );
    for case in &peers {
        assert_eq!(
            case.status,
            CaseStatus::Passed,
            "{}: {}",
            case.id,
            case.detail
        );
        assert!(case.required, "{}", case.id);
    }
    // The report says which request shapes were compared, including a valid signature.
    let compared = peers
        .iter()
        .find(|case| case.id == "peers.credential_independent")
        .unwrap()
        .evidence
        .as_ref()
        .unwrap()["same_bytes_for"]
        .clone();
    assert_eq!(
        compared,
        json!([
            "no_credential",
            "writer_bearer",
            "reader_bearer",
            "unknown_bearer",
            "malformed_signature_headers",
            "bearer_with_signature_headers",
            "query_string",
            "valid_request_signature"
        ])
    );
    let text = report.to_json().to_string();
    assert!(!text.contains("token-writer") && !text.contains(&"07".repeat(32)));
}

#[test]
fn the_public_runner_watches_a_list_expire_on_this_host() {
    use agentciv_conformance::{CaseStatus, PEERS_EXPIRY_CASES, run_peers_expiry};
    let directory = tempdir().unwrap();
    let runtime = tokio::runtime::Runtime::new().unwrap();
    // The list is signed before the host starts, and a loaded Windows runner has taken more than
    // five seconds from signing to the first fetch. Twenty seconds keeps the observation inside
    // the runner's 60 second bound with room for a slow start.
    let host = start_loopback(&runtime, directory.path(), 20);
    let report = run_peers_expiry(&host.discovery);
    drop(host);
    assert_eq!(report.scope, "bounded-peers-expiry");
    assert_eq!(
        report.cases.iter().map(|case| case.id).collect::<Vec<_>>(),
        PEERS_EXPIRY_CASES
    );
    for case in &report.cases {
        assert_eq!(
            case.status,
            CaseStatus::Passed,
            "{}: {}",
            case.id,
            case.detail
        );
    }
    assert!(report.passed());

    // A list with a week left is not a bounded observation, and the runner says so at once.
    let directory = tempdir().unwrap();
    let host = start_loopback(&runtime, directory.path(), 7 * 86_400);
    let report = run_peers_expiry(&host.discovery);
    drop(host);
    assert!(!report.passed());
    assert_eq!(report.cases.len(), 1);
    assert_eq!(report.cases[0].id, "peers_expiry.observation");
    assert_eq!(
        report.cases[0].detail,
        "the expiry observation needs a disposable list with 1 to 60 seconds left"
    );
}
