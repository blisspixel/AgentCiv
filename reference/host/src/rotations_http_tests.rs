//! `discovery.room_key_rotations` over HTTP: descriptor fields, exact bytes with and without
//! credentials, caching headers, methods, absence when unconfigured, and every startup refusal.
use std::path::Path;
use std::sync::Arc;

use reqwest::Method;
use reqwest::header::AUTHORIZATION;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tempfile::tempdir;

use crate::peers::tests::{room_key, seconds, test_key};
use crate::peers::{Clock, DiscoveryConfig, ROOM_KEYS_PATH, RoomKey, check_config};
use crate::signature::{self, SignatureAlg};
use crate::tests::{body_json, client, config};
use crate::{HostConfig, HostError, Visibility, start_host};

const VECTORS: &str = include_str!("../../../conformance/vectors/room-key-rotation-vectors.json");
const WORLD: &str = "civ:example-commons.01";
const ORIGIN: &str = "https://commons.example.org";
pub(crate) const NOW: &str = "2026-12-03T00:00:00Z";

fn vectors() -> Value {
    serde_json::from_str(VECTORS).expect("vectors")
}

/// The exact `document_json` of one recorded case, as a file with a final line feed.
pub(crate) fn vector_document(id: &str) -> Vec<u8> {
    let text = vectors()["cases"]
        .as_array()
        .expect("cases")
        .iter()
        .find(|case| case["id"] == id)
        .and_then(|case| case["document_json"].as_str().map(str::to_owned))
        .expect("case");
    format!("{text}\n").into_bytes()
}

pub(crate) fn vector_key(name: &str) -> RoomKey {
    let key = &vectors()["keys"][name];
    RoomKey {
        alg: SignatureAlg::parse(key["alg"].as_str().expect("alg")).expect("known alg"),
        public_key: signature::canonical_b64decode(key["pubkey_b64"].as_str().expect("key"))
            .expect("base64"),
    }
}

pub(crate) fn at(now: &str) -> Clock {
    let fixed = seconds(now);
    Arc::new(move || fixed)
}

/// A host configured as the vector file's room, serving `document` with `room_keys`.
pub(crate) fn settings(directory: &Path, document: &[u8], room_keys: Vec<RoomKey>) -> HostConfig {
    static FILES: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let index = FILES.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let path = directory.join(format!("room-keys-{index}.json"));
    std::fs::write(&path, document).unwrap();
    let mut settings = config(directory, Visibility::SenderOnly);
    settings.world_id = WORLD.to_owned();
    settings.public_origin = Some(ORIGIN.to_owned());
    settings.discovery = DiscoveryConfig {
        peers_path: None,
        room_keys,
        referral_preference: None,
        room_key_rotations_path: Some(path),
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

pub(crate) fn base_of(host: &crate::TestHost) -> String {
    host.discovery
        .trim_end_matches("/.well-known/agentciv")
        .to_owned()
}

pub(crate) async fn refused(settings: HostConfig, now: &str) -> String {
    match start_host(settings, &[], at(now)).await {
        Err(HostError::Config(detail)) => detail,
        Err(other) => panic!("unexpected error: {other}"),
        Ok(_) => panic!("the host started"),
    }
}

#[tokio::test]
async fn a_rotation_document_is_served_byte_for_byte_whatever_the_request_carries() {
    let directory = tempdir().unwrap();
    let document = vector_document("valid-ed25519-chain");
    let head = vector_key("key_e3");
    let host = start_host(
        settings(directory.path(), &document, vec![head.clone()]),
        &[],
        at(NOW),
    )
    .await
    .unwrap();
    let base = base_of(&host);
    tokio::task::spawn_blocking(move || {
        let found = body_json(
            client()
                .get(format!("{base}/.well-known/agentciv"))
                .send()
                .unwrap(),
        );
        let schema: Value =
            serde_json::from_str(include_str!("../../../schemas/world.schema.json")).unwrap();
        assert!(
            jsonschema::validator_for(&schema).unwrap().is_valid(&found),
            "{found}"
        );
        assert!(
            found["capabilities"]
                .as_array()
                .unwrap()
                .contains(&json!("discovery.room_key_rotations"))
        );
        assert!(
            !found["capabilities"]
                .as_array()
                .unwrap()
                .contains(&json!("discovery.peers"))
        );
        assert_eq!(
            found["endpoints"]["room_key_rotations"],
            format!("{ORIGIN}{ROOM_KEYS_PATH}")
        );
        assert_eq!(found["authentication"]["room_key_rotations"], "none");
        assert_eq!(found["room_keys"], json!([head.descriptor()]));

        let url = format!("{base}{ROOM_KEYS_PATH}");
        let etag = format!("\"{}\"", sha256(&document));
        for request in [
            client().get(&url),
            client()
                .get(&url)
                .header(AUTHORIZATION, "Bearer token-writer"),
            client().get(&url).header(AUTHORIZATION, "Bearer wrong"),
            client()
                .get(&url)
                .header("x-agentciv-key-id", "0".repeat(64))
                .header("x-agentciv-sig", "AAAA"),
            client().get(format!("{url}?after=1")),
        ] {
            let response = request.send().unwrap();
            assert_eq!(response.status(), 200);
            assert_eq!(response.headers()["content-type"], "application/json");
            assert_eq!(response.headers()["etag"], etag.as_str());
            assert_eq!(response.headers()["cache-control"], "public, max-age=3600");
            assert_eq!(response.bytes().unwrap().as_ref(), document.as_slice());
        }
        let head_response = client().head(&url).send().unwrap();
        assert_eq!(head_response.status(), 200);
        assert_eq!(head_response.headers()["etag"], etag.as_str());
        assert!(head_response.bytes().unwrap().is_empty());
        for method in [Method::POST, Method::PUT, Method::DELETE] {
            let response = client().request(method, &url).send().unwrap();
            assert_eq!(response.status(), 405);
            let allow = response.headers()["allow"].to_str().unwrap().to_owned();
            assert!(allow.contains("GET") && allow.contains("HEAD"), "{allow}");
        }
    })
    .await
    .unwrap();
    drop(host);
}

#[tokio::test]
async fn a_committed_chain_is_served_unchanged() {
    // Pre-rotation needs nothing new from the host: it checks the commitments at startup with
    // the shared verifier and serves the operator's bytes.
    let directory = tempdir().unwrap();
    let document = vector_document("valid-committed-chain");
    let host = start_host(
        settings(directory.path(), &document, vec![vector_key("key_e3")]),
        &[],
        at(NOW),
    )
    .await
    .unwrap();
    let url = format!("{}{ROOM_KEYS_PATH}", base_of(&host));
    let served = tokio::task::spawn_blocking(move || {
        client().get(url).send().unwrap().bytes().unwrap().to_vec()
    })
    .await
    .unwrap();
    assert_eq!(served, document);
    drop(host);
}

#[tokio::test]
async fn without_the_setting_nothing_is_advertised_or_served() {
    let directory = tempdir().unwrap();
    let mut settings = config(directory.path(), Visibility::SenderOnly);
    settings.discovery = DiscoveryConfig {
        room_keys: vec![room_key(&test_key("room"))],
        ..DiscoveryConfig::default()
    };
    let host = start_host(settings, &[], at(NOW)).await.unwrap();
    let base = base_of(&host);
    tokio::task::spawn_blocking(move || {
        let found = body_json(
            client()
                .get(format!("{base}/.well-known/agentciv"))
                .send()
                .unwrap(),
        );
        assert!(found["endpoints"].get("room_key_rotations").is_none());
        assert!(found["authentication"].get("room_key_rotations").is_none());
        let response = client()
            .get(format!("{base}{ROOM_KEYS_PATH}"))
            .send()
            .unwrap();
        assert_eq!(response.status(), 404);
        assert_eq!(body_json(response)["code"], "not_found");
    })
    .await
    .unwrap();
    drop(host);
}

#[tokio::test]
async fn every_startup_refusal_has_a_fixed_diagnostic() {
    // Each case gets its own directory: a store remembers the world it belongs to.
    let directories: Vec<_> = (0..11).map(|_| tempdir().unwrap()).collect();
    let mut next = directories.iter().map(tempfile::TempDir::path);
    let chain = vector_document("valid-ed25519-chain");
    let head = || vec![vector_key("key_e3")];
    let cases: Vec<(HostConfig, &str, &str)> = vec![
        (
            settings(next.next().unwrap(), &chain, vec![vector_key("key_e2")]),
            NOW,
            "room key rotations refused: rotation_head_mismatch",
        ),
        (
            {
                let mut other = settings(next.next().unwrap(), &chain, head());
                other.world_id = "civ:another-room.01".to_owned();
                other
            },
            NOW,
            "room key rotations refused: publisher_world_mismatch",
        ),
        (
            {
                let mut other = settings(next.next().unwrap(), &chain, head());
                other.public_origin = Some("https://elsewhere.example.org".to_owned());
                other
            },
            NOW,
            "room key rotations refused: publisher_mismatch",
        ),
        (
            settings(next.next().unwrap(), &chain, head()),
            "2026-12-01T23:54:59Z",
            "room key rotations refused: not_yet_valid",
        ),
        (
            settings(
                next.next().unwrap(),
                &vector_document("signature-bit-flip"),
                head(),
            ),
            NOW,
            "room key rotations refused: cryptographic_verification_failed",
        ),
        (
            settings(
                next.next().unwrap(),
                &vector_document("missing-new-key-signature"),
                vec![vector_key("key_e2")],
            ),
            NOW,
            "room key rotations refused: missing_rotation_signature",
        ),
        // Pre-rotation: statement 1 committed to e3, so a move to e5, a statement without its
        // own commitment, or a committed set of another size stops startup.
        (
            settings(
                next.next().unwrap(),
                &vector_document("commitment-mismatch"),
                vec![vector_key("key_e5")],
            ),
            NOW,
            "room key rotations refused: rotation_commitment_mismatch",
        ),
        (
            settings(
                next.next().unwrap(),
                &vector_document("commitment-dropped"),
                head(),
            ),
            NOW,
            "room key rotations refused: rotation_commitment_dropped",
        ),
        (
            settings(
                next.next().unwrap(),
                &vector_document("commitment-size-mismatch"),
                head(),
            ),
            NOW,
            "room key rotations refused: rotation_commitment_size_mismatch",
        ),
        (
            settings(next.next().unwrap(), &[b' '; 262_145], head()),
            NOW,
            "room key rotations refused: room_key_rotations_too_large",
        ),
        (
            {
                let mut missing = settings(next.next().unwrap(), &chain, head());
                missing.discovery.room_key_rotations_path =
                    Some(Path::new("/nonexistent/absent.json").to_path_buf());
                missing
            },
            NOW,
            "room key rotations file could not be read",
        ),
    ];
    for (settings, now, expected) in cases {
        assert_eq!(refused(settings, now).await, expected);
    }
}

#[test]
fn a_rotation_document_needs_a_room_key() {
    let settings = DiscoveryConfig {
        room_key_rotations_path: Some("room-keys.json".into()),
        ..DiscoveryConfig::default()
    };
    assert_eq!(
        check_config(&settings),
        Err("room key rotations need at least one room key")
    );
}
