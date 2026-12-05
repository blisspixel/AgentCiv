//! `discovery.webfinger` over HTTP: the descriptor fields, the answer for the origin and the
//! world id, link filtering, the identical refusal for every other resource, bad queries,
//! cross-origin reads, methods, credential independence, and the configuration switch.
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering};

use reqwest::Method;
use reqwest::blocking::Response;
use reqwest::header::{ACCESS_CONTROL_ALLOW_ORIGIN, AUTHORIZATION, CACHE_CONTROL, CONTENT_TYPE};
use serde_json::{Value, json};
use tempfile::tempdir;

use crate::peers::tests::{NOT_AFTER, NOW, seconds, vector_list, vector_room_key};
use crate::peers::{Clock, DiscoveryConfig, PEERS_PATH, ROOM_KEYS_PATH};
use crate::rotations_http_tests::{vector_document, vector_key};
use crate::tests::{body_json, client, config};
use crate::webfinger::{REL_PEERS, REL_ROOM, REL_ROOM_KEYS, WEBFINGER_PATH};
use crate::{HostConfig, Visibility, load_config, start_host};

const WORLD: &str = "civ:example-commons.01";
const ORIGIN: &str = "https://commons.example.org";

fn movable(now: &str) -> (Clock, Arc<AtomicI64>) {
    let time = Arc::new(AtomicI64::new(seconds(now)));
    let reader = Arc::clone(&time);
    (Arc::new(move || reader.load(Ordering::SeqCst)), time)
}

fn settings(directory: &std::path::Path, webfinger: bool) -> HostConfig {
    let mut settings = config(directory, Visibility::SenderOnly);
    settings.world_id = WORLD.to_owned();
    settings.public_origin = Some(ORIGIN.to_owned());
    settings.discovery = DiscoveryConfig {
        webfinger,
        ..DiscoveryConfig::default()
    };
    settings
}

fn base_of(host: &crate::TestHost) -> String {
    host.discovery
        .trim_end_matches("/.well-known/agentciv")
        .to_owned()
}

fn get(base: &str, query: &str) -> Response {
    client()
        .get(format!("{base}{WEBFINGER_PATH}{query}"))
        .send()
        .unwrap()
}

fn header(response: &Response, name: reqwest::header::HeaderName) -> String {
    response
        .headers()
        .get(name)
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default()
        .to_owned()
}

fn assert_jrd_schema(document: &Value) {
    let schema: Value =
        serde_json::from_str(include_str!("../../../schemas/webfinger-jrd.schema.json")).unwrap();
    let validator = jsonschema::validator_for(&schema).unwrap();
    assert!(validator.is_valid(document), "{document}");
}

fn rels(document: &Value) -> Vec<String> {
    document["links"]
        .as_array()
        .unwrap()
        .iter()
        .map(|link| link["rel"].as_str().unwrap().to_owned())
        .collect()
}

#[tokio::test]
async fn the_world_is_answered_by_origin_and_id_and_nothing_else() {
    let directory = tempdir().unwrap();
    let host = start_host(settings(directory.path(), true), &[], movable(NOW).0)
        .await
        .unwrap();
    let base = base_of(&host);
    tokio::task::spawn_blocking(move || {
        let descriptor = body_json(
            client()
                .get(format!("{base}/.well-known/agentciv"))
                .send()
                .unwrap(),
        );
        assert!(
            descriptor["capabilities"]
                .as_array()
                .unwrap()
                .contains(&json!("discovery.webfinger"))
        );
        assert_eq!(
            descriptor["endpoints"]["webfinger"],
            format!("{ORIGIN}{WEBFINGER_PATH}")
        );
        assert_eq!(descriptor["authentication"]["webfinger"], "none");

        let response = get(&base, "?resource=https%3A%2F%2Fcommons.example.org");
        assert_eq!(response.status(), 200);
        assert_eq!(header(&response, CONTENT_TYPE), "application/jrd+json");
        assert_eq!(header(&response, ACCESS_CONTROL_ALLOW_ORIGIN), "*");
        assert_eq!(header(&response, CACHE_CONTROL), "public, max-age=300");
        let by_origin = response.bytes().unwrap();
        let document: Value = serde_json::from_slice(&by_origin).unwrap();
        assert_jrd_schema(&document);
        assert_eq!(
            document,
            json!({
                "subject": ORIGIN,
                "aliases": [WORLD],
                "properties": {"https://agentciv.io/ns/content-trust": "untrusted_webfinger_jrd"},
                "links": [{"rel": REL_ROOM, "type": "application/json",
                    "href": format!("{ORIGIN}/.well-known/agentciv")}]
            })
        );
        // The world id, the origin with a trailing slash, and any credential give the same bytes.
        for query in [
            "?resource=civ%3Aexample-commons.01",
            "?resource=civ:example-commons.01",
            "?resource=https://commons.example.org/",
        ] {
            let same = get(&base, query);
            assert_eq!(same.status(), 200, "{query}");
            assert_eq!(same.bytes().unwrap(), by_origin, "{query}");
        }
        for token in ["writer-token", "unknown"] {
            let same = client()
                .get(format!("{base}{WEBFINGER_PATH}?resource={WORLD}"))
                .header(AUTHORIZATION, format!("Bearer {token}"))
                .send()
                .unwrap();
            assert_eq!(same.status(), 200);
            assert_eq!(same.bytes().unwrap(), by_origin);
        }
        // A `rel` that matches nothing leaves an empty link array.
        let filtered = body_json(get(
            &base,
            "?resource=civ:example-commons.01&rel=https%3A%2F%2Fagentciv.io%2Frel%2Fpeers",
        ));
        assert_eq!(filtered["links"], json!([]));
        assert_jrd_schema(&filtered);

        // Every other resource gets one identical refusal that echoes nothing.
        let mut refusals = Vec::new();
        for query in [
            "?resource=acct%3Aagent%3Awriter%40commons.example.org",
            "?resource=agent%3Awriter",
            "?resource=https%3A%2F%2Fother.example.org",
            "?resource=civ%3Aother",
            "?resource=http%3A%2F%2Fcommons.example.org",
        ] {
            let refused = get(&base, query);
            assert_eq!(refused.status(), 404, "{query}");
            assert_eq!(header(&refused, ACCESS_CONTROL_ALLOW_ORIGIN), "*");
            refusals.push(refused.bytes().unwrap());
        }
        assert!(refusals.windows(2).all(|pair| pair[0] == pair[1]));
        let refusal: Value = serde_json::from_slice(&refusals[0]).unwrap();
        assert_eq!(refusal["code"], "not_found");

        for query in [
            "",
            "?",
            "?rel=x",
            "?resource=",
            "?resource=a&resource=a",
            "?resource=%zz",
        ] {
            let bad = get(&base, query);
            assert_eq!(bad.status(), 400, "{query}");
            assert_eq!(header(&bad, ACCESS_CONTROL_ALLOW_ORIGIN), "*");
            assert_eq!(body_json(bad)["code"], "invalid_webfinger_query");
        }

        let head = client()
            .head(format!("{base}{WEBFINGER_PATH}?resource={WORLD}"))
            .send()
            .unwrap();
        assert_eq!(head.status(), 200);
        assert!(head.bytes().unwrap().is_empty());
        for method in [Method::POST, Method::PUT, Method::DELETE] {
            let refused = client()
                .request(
                    method.clone(),
                    format!("{base}{WEBFINGER_PATH}?resource={WORLD}"),
                )
                .send()
                .unwrap();
            assert_eq!(refused.status(), 405, "{method}");
            let allow = header(&refused, reqwest::header::ALLOW);
            assert!(allow.contains("GET") && allow.contains("HEAD"), "{allow}");
        }
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn without_the_setting_nothing_is_answered_or_advertised() {
    let directory = tempdir().unwrap();
    let host = start_host(settings(directory.path(), false), &[], movable(NOW).0)
        .await
        .unwrap();
    let base = base_of(&host);
    tokio::task::spawn_blocking(move || {
        let descriptor = body_json(
            client()
                .get(format!("{base}/.well-known/agentciv"))
                .send()
                .unwrap(),
        );
        assert!(
            !descriptor["capabilities"]
                .as_array()
                .unwrap()
                .contains(&json!("discovery.webfinger"))
        );
        assert!(descriptor["endpoints"].get("webfinger").is_none());
        assert!(descriptor["authentication"].get("webfinger").is_none());
        let response = get(&base, &format!("?resource={WORLD}"));
        assert_eq!(response.status(), 404);
        assert!(
            response
                .headers()
                .get(ACCESS_CONTROL_ALLOW_ORIGIN)
                .is_none()
        );
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn served_discovery_documents_are_linked_while_they_are_served() {
    let directory = tempdir().unwrap();
    let list_path = directory.path().join("peers.json");
    std::fs::write(&list_path, format!("{}\n", vector_list("valid-composite"))).unwrap();
    let mut with_list = settings(directory.path(), true);
    with_list.discovery.peers_path = Some(list_path);
    with_list.discovery.room_keys = vec![vector_room_key("room_a")];
    let (clock, time) = movable(NOW);
    let host = start_host(with_list, &[], clock).await.unwrap();
    let base = base_of(&host);
    tokio::task::spawn_blocking(move || {
        let document = body_json(get(&base, &format!("?resource={WORLD}")));
        assert_eq!(rels(&document), [REL_ROOM, REL_PEERS]);
        assert_eq!(
            document["links"][1]["href"],
            format!("{ORIGIN}{PEERS_PATH}")
        );
        // Ten seconds before `not_after`, the answer is cached no longer than the list.
        time.store(seconds(NOT_AFTER) - 10, Ordering::SeqCst);
        let near = get(&base, &format!("?resource={WORLD}"));
        assert_eq!(header(&near, CACHE_CONTROL), "public, max-age=10");
        time.store(seconds(NOT_AFTER) + 1, Ordering::SeqCst);
        let after = body_json(get(&base, &format!("?resource={WORLD}")));
        assert_eq!(rels(&after), [REL_ROOM]);
    })
    .await
    .unwrap();

    let directory = tempdir().unwrap();
    let mut with_rotations = crate::rotations_http_tests::settings(
        directory.path(),
        &vector_document("valid-ed25519-chain"),
        vec![vector_key("key_e3")],
    );
    with_rotations.discovery.webfinger = true;
    let host = start_host(
        with_rotations,
        &[],
        crate::rotations_http_tests::at(crate::rotations_http_tests::NOW),
    )
    .await
    .unwrap();
    let base = base_of(&host);
    tokio::task::spawn_blocking(move || {
        let document = body_json(get(&base, &format!("?resource={ORIGIN}")));
        assert_jrd_schema(&document);
        assert_eq!(rels(&document), [REL_ROOM, REL_ROOM_KEYS]);
        assert_eq!(
            document["links"][1]["href"],
            format!("{ORIGIN}{ROOM_KEYS_PATH}")
        );
    })
    .await
    .unwrap();
}

#[test]
fn the_configuration_file_turns_it_on() {
    let directory = tempdir().unwrap();
    let path = directory.path().join("host.json");
    let mut file = json!({"world_id":"civ:local","title":"Local",
        "database_path": directory.path().join("db.sqlite"), "listen":"127.0.0.1:0",
        "visibility":"members","retention_seconds":86400,"max_payload_bytes":65536,
        "credentials":[{"principal":"agent:a","token":"t","read":true,"write":true}]});
    std::fs::write(&path, file.to_string()).unwrap();
    assert!(!load_config(&path).unwrap().discovery.webfinger);
    file["webfinger"] = json!(true);
    std::fs::write(&path, file.to_string()).unwrap();
    assert!(load_config(&path).unwrap().discovery.webfinger);
    file["webfinger"] = json!("yes");
    std::fs::write(&path, file.to_string()).unwrap();
    assert!(load_config(&path).is_err());
}

/// The status line of one raw request whose query carries bytes a client would normally
/// percent-encode, sent as they are.
fn raw_status(base: &str, query: &[u8]) -> String {
    use std::io::{Read, Write};
    let address = base.trim_start_matches("http://");
    let mut stream = std::net::TcpStream::connect(address).unwrap();
    let mut request = format!("GET {WEBFINGER_PATH}?").into_bytes();
    request.extend_from_slice(query);
    request.extend_from_slice(
        format!(" HTTP/1.1\r\nHost: {address}\r\nConnection: close\r\n\r\n").as_bytes(),
    );
    stream.write_all(&request).unwrap();
    let mut answer = Vec::new();
    let _ = stream.read_to_end(&mut answer);
    String::from_utf8_lossy(&answer)
        .lines()
        .next()
        .unwrap_or_default()
        .to_owned()
}

#[tokio::test]
async fn unescaped_bytes_in_a_query_are_judged_as_their_utf8_text() {
    let directory = tempdir().unwrap();
    let host = start_host(settings(directory.path(), true), &[], movable(NOW).0)
        .await
        .unwrap();
    let base = base_of(&host);
    tokio::task::spawn_blocking(move || {
        // 200 two-byte characters are 400 bytes of resource: inside the limit, not this world.
        let mut within = b"resource=".to_vec();
        within.extend("\u{e9}".repeat(200).as_bytes());
        let status = raw_status(&base, &within);
        assert!(status.contains(" 404 "), "{status}");
        // 300 of them are 600 bytes: over the limit.
        let mut over = b"resource=".to_vec();
        over.extend("\u{e9}".repeat(300).as_bytes());
        let status = raw_status(&base, &over);
        assert!(status.contains(" 400 "), "{status}");
        // A byte that is not UTF-8 is a malformed query.
        let status = raw_status(&base, b"resource=\xff");
        assert!(status.contains(" 400 "), "{status}");
    })
    .await
    .unwrap();
}
