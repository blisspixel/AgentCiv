//! `world.oversight`: one constant notice, the same bytes for every reader, content-addressed
//! history, and the visible `oversight.changed` event.
use crate::tests::{body_json, client, config};
use crate::{
    Credential, HostConfig, HostError, OVERSIGHT_NOTICE_INVALID, Visibility, load_config,
    start_test_host,
};
use reqwest::header::AUTHORIZATION;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use tempfile::tempdir;

const NOTICE: &[u8] = include_bytes!("../../../conformance/fixtures/valid/oversight-notice.json");
const SECOND: &[u8] = br#"{"format":"agentciv-oversight-notice/0.1-draft","categories":["action_log","rate_limit"],"coverage":"Any request to this host may be recorded at any time.","not_disclosed":["thresholds"],"retention_days":null,"contact":"operator role"}"#;
/// The two credentialed readers and the unauthenticated one compared in every constancy check.
const READERS: [Option<&str>; 4] = [
    Some("token-writer"),
    Some("token-reader"),
    Some("token-peer"),
    None,
];

fn sha256(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn settings(directory: &Path, notice: Option<&[u8]>) -> HostConfig {
    let mut settings = config(directory, Visibility::SenderOnly);
    settings.credentials.push(Credential {
        principal: "agent:peer".to_owned(),
        token: Some("token-peer".to_owned()),
        read: true,
        write: true,
    });
    settings.oversight_notice = notice.map(|bytes| {
        let path = directory.join("oversight.json");
        std::fs::write(&path, bytes).unwrap();
        path
    });
    settings
}

async fn base(settings: HostConfig) -> (crate::TestHost, String) {
    let host = start_test_host(settings).await.unwrap();
    let base = host
        .discovery
        .trim_end_matches("/.well-known/agentciv")
        .to_owned();
    (host, base)
}

fn get(url: &str, token: Option<&str>) -> reqwest::blocking::Response {
    let request = client().get(url);
    match token {
        Some(token) => request.header(AUTHORIZATION, format!("Bearer {token}")),
        None => request,
    }
    .send()
    .unwrap()
}

fn oversight_events(base: &str, token: &str) -> Vec<Value> {
    body_json(get(&format!("{base}/events"), Some(token)))["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|event| event["kind"] == "oversight.changed")
        .cloned()
        .collect()
}

fn validate_event(event: &Value) {
    let message: Value =
        serde_json::from_str(include_str!("../../../schemas/message.schema.json")).unwrap();
    let id = message["$id"].as_str().unwrap().to_owned();
    let registry = jsonschema::Registry::new().add(&id, message).unwrap();
    let registry = registry.prepare().unwrap();
    let schema: Value =
        serde_json::from_str(include_str!("../../../schemas/event.schema.json")).unwrap();
    let validator = jsonschema::options()
        .with_registry(&registry)
        .build(&schema)
        .unwrap();
    assert!(validator.is_valid(event), "{event}");
}

/// Every reader receives byte-identical notice bytes, headers, and descriptor pointer.
fn assert_constant(url: &str, expected: &[u8]) {
    let digest = sha256(expected);
    let mut pointers = Vec::new();
    for token in READERS {
        let response = get(&format!("{url}/oversight"), token);
        assert_eq!(response.status(), 200, "{token:?}");
        assert_eq!(response.headers()["etag"], format!("\"{digest}\""));
        assert_eq!(response.headers()["content-type"], "application/json");
        assert_eq!(response.headers()["cache-control"], "no-cache");
        assert_eq!(response.bytes().unwrap().as_ref(), expected, "{token:?}");
        let descriptor = body_json(get(&format!("{url}/.well-known/agentciv"), token));
        assert_eq!(descriptor["oversight"]["sha256"], digest);
        pointers.push(descriptor["oversight"].clone());
    }
    assert!(pointers.windows(2).all(|pair| pair[0] == pair[1]));
}

#[tokio::test]
async fn notice_is_constant_for_every_reader_and_its_history_is_visible() {
    let directory = tempdir().unwrap();
    let first_sha = sha256(NOTICE);
    let (host, url) = base(settings(directory.path(), Some(NOTICE))).await;
    let expected = first_sha.clone();
    tokio::task::spawn_blocking(move || {
        let descriptor = body_json(get(&format!("{url}/.well-known/agentciv"), None));
        assert!(
            descriptor["capabilities"]
                .as_array()
                .unwrap()
                .contains(&json!("world.oversight"))
        );
        assert_eq!(
            descriptor["endpoints"]["oversight"],
            format!("{url}/oversight")
        );
        assert_eq!(descriptor["authentication"]["oversight"], "none");
        assert_eq!(descriptor["oversight"]["version"], 1);
        assert_eq!(descriptor["oversight"]["previous_sha256"], Value::Null);
        assert!(descriptor["oversight"].get("media_type").is_none());
        assert_constant(&url, NOTICE);
        let addressed = get(&format!("{url}/oversight/sha256/{expected}"), None);
        assert_eq!(addressed.status(), 200);
        assert_eq!(
            addressed.headers()["cache-control"],
            "public, max-age=31536000, immutable"
        );
        assert_eq!(addressed.bytes().unwrap().as_ref(), NOTICE);
        for path in [
            format!("/oversight/sha256/{}", "0".repeat(64)),
            format!("/oversight/sha256/{}", "A".repeat(64)),
            "/oversight/sha256/abc".to_owned(),
        ] {
            assert_eq!(get(&format!("{url}{path}"), None).status(), 404, "{path}");
        }
        // Visible to every principal under sender_only, with no actor.
        for token in ["token-writer", "token-reader", "token-peer"] {
            let events = oversight_events(&url, token);
            assert_eq!(events.len(), 1, "{token}");
            validate_event(&events[0]);
            assert_eq!(events[0]["actor"], Value::Null);
            assert_eq!(
                events[0]["body"]["oversight"],
                json!({"sha256": expected, "previous_sha256": null, "version": 1,
                    "byte_length": NOTICE.len()})
            );
            assert_eq!(
                events[0]["timestamp"],
                descriptor["oversight"]["changed_at"]
            );
        }
    })
    .await
    .unwrap();
    drop(host);

    // The same file across a restart appends nothing.
    let (host, url) = base(settings(directory.path(), Some(NOTICE))).await;
    tokio::task::spawn_blocking(move || {
        assert_eq!(oversight_events(&url, "token-reader").len(), 1);
    })
    .await
    .unwrap();
    drop(host);

    // A changed file appends version 2 once; the earlier bytes stay fetchable.
    let second_sha = sha256(SECOND);
    let (host, url) = base(settings(directory.path(), Some(SECOND))).await;
    let (old, new) = (first_sha.clone(), second_sha.clone());
    tokio::task::spawn_blocking(move || {
        assert_constant(&url, SECOND);
        let events = oversight_events(&url, "token-peer");
        assert_eq!(events.len(), 2);
        assert_eq!(events[1]["body"]["oversight"]["version"], 2);
        assert_eq!(events[1]["body"]["oversight"]["previous_sha256"], old);
        assert_eq!(events[1]["body"]["oversight"]["sha256"], new);
        let earlier = get(
            &format!("{url}/oversight/sha256/{old}"),
            Some("token-reader"),
        );
        assert_eq!(earlier.bytes().unwrap().as_ref(), NOTICE);
    })
    .await
    .unwrap();
    drop(host);

    // Removal records a null digest; the descriptor keeps the history pointer.
    let (host, url) = base(settings(directory.path(), None)).await;
    let (old, new) = (first_sha.clone(), second_sha.clone());
    tokio::task::spawn_blocking(move || {
        let events = oversight_events(&url, "token-reader");
        assert_eq!(events.len(), 3);
        validate_event(&events[2]);
        assert_eq!(
            events[2]["body"]["oversight"],
            json!({"sha256": null, "previous_sha256": new, "version": 3, "byte_length": null})
        );
        for token in READERS {
            let descriptor = body_json(get(&format!("{url}/.well-known/agentciv"), token));
            assert_eq!(descriptor["oversight"]["sha256"], Value::Null);
            assert_eq!(descriptor["oversight"]["version"], 3);
            assert_eq!(get(&format!("{url}/oversight"), token).status(), 404);
        }
        assert_eq!(
            get(&format!("{url}/oversight/sha256/{old}"), None).status(),
            200
        );
    })
    .await
    .unwrap();
    drop(host);
    let (host, url) = base(settings(directory.path(), None)).await;
    tokio::task::spawn_blocking(move || {
        assert_eq!(oversight_events(&url, "token-reader").len(), 3);
    })
    .await
    .unwrap();
    drop(host);
}

#[tokio::test]
async fn a_world_without_a_notice_does_not_advertise_one() {
    let directory = tempdir().unwrap();
    let (_host, url) = base(settings(directory.path(), None)).await;
    tokio::task::spawn_blocking(move || {
        let descriptor = body_json(get(&format!("{url}/.well-known/agentciv"), None));
        assert!(
            !descriptor["capabilities"]
                .as_array()
                .unwrap()
                .contains(&json!("world.oversight"))
        );
        assert!(descriptor["endpoints"].get("oversight").is_none());
        assert!(descriptor["authentication"].get("oversight").is_none());
        assert!(descriptor.get("oversight").is_none());
        assert_eq!(get(&format!("{url}/oversight"), None).status(), 404);
        assert!(oversight_events(&url, "token-reader").is_empty());
    })
    .await
    .unwrap();
}

fn refusal(result: Result<crate::TestHost, HostError>) -> String {
    match result {
        Err(HostError::Config(detail)) => detail,
        Err(error) => panic!("unexpected host error: {error}"),
        Ok(_) => panic!("host started with an invalid oversight notice"),
    }
}

#[tokio::test]
async fn an_invalid_notice_refuses_startup_with_one_fixed_error_and_records_nothing() {
    let directory = tempdir().unwrap();
    let mut invalid = Vec::new();
    let fixtures = root().join("conformance/fixtures/invalid/oversight-notice");
    for entry in std::fs::read_dir(fixtures).unwrap() {
        invalid.push(std::fs::read(entry.unwrap().path()).unwrap());
    }
    assert!(invalid.len() >= 10);
    let text = String::from_utf8(NOTICE.to_vec()).unwrap();
    let mut padded = text.trim_end().to_owned();
    padded.push_str(&" ".repeat(4097 - padded.len()));
    invalid.extend([
        padded.into_bytes(),
        Vec::new(),
        b"not json".to_vec(),
        b"[]".to_vec(),
        text.replacen('{', "{\"contact\":\"other\",", 1)
            .into_bytes(),
        {
            let mut bytes = NOTICE.to_vec();
            bytes[text.find("operator").unwrap()] = 0xff;
            bytes
        },
        [&[0xef, 0xbb, 0xbf][..], NOTICE].concat(),
        text.replacen("\"coverage\"", "\"coverage\": NaN, \"x\"", 1)
            .into_bytes(),
    ]);
    for bytes in &invalid {
        let detail = refusal(start_test_host(settings(directory.path(), Some(bytes))).await);
        assert_eq!(detail, OVERSIGHT_NOTICE_INVALID, "{bytes:?}");
    }
    // A notice of exactly the cap is served.
    let mut exact = text.trim_end().to_owned();
    exact.push_str(&" ".repeat(4096 - exact.len()));
    let (host, url) = base(settings(directory.path(), Some(exact.as_bytes()))).await;
    tokio::task::spawn_blocking(move || {
        let response = get(&format!("{url}/oversight"), None);
        assert_eq!(response.bytes().unwrap().len(), 4096);
        assert_eq!(oversight_events(&url, "token-writer").len(), 1);
    })
    .await
    .unwrap();
    drop(host);

    // A missing file is refused, and a refused start in a fresh world records nothing.
    let fresh = tempdir().unwrap();
    let mut missing = settings(fresh.path(), None);
    missing.oversight_notice = Some(fresh.path().join("absent.json"));
    assert_eq!(
        refusal(start_test_host(missing).await),
        "oversight notice file could not be read"
    );
    let refused = settings(fresh.path(), Some(b"{}"));
    assert_eq!(
        refusal(start_test_host(refused).await),
        OVERSIGHT_NOTICE_INVALID
    );
    let (host, url) = base(settings(fresh.path(), None)).await;
    tokio::task::spawn_blocking(move || {
        assert!(oversight_events(&url, "token-reader").is_empty());
    })
    .await
    .unwrap();
    drop(host);
}

#[test]
fn configuration_file_names_the_notice_path() {
    let directory = tempdir().unwrap();
    let path = directory.path().join("host.json");
    let notice = directory.path().join("oversight.json");
    let mut file = json!({"world_id":"civ:local","title":"Local",
        "database_path": directory.path().join("world.sqlite"),"listen":"127.0.0.1:0",
        "visibility":"members","retention_seconds":60,"max_payload_bytes":1024,
        "credentials":[{"principal":"agent:a","token":"t","read":true,"write":true}]});
    std::fs::write(&path, file.to_string()).unwrap();
    assert!(load_config(&path).unwrap().oversight_notice.is_none());
    file["oversight_notice_path"] = json!(notice);
    std::fs::write(&path, file.to_string()).unwrap();
    assert_eq!(load_config(&path).unwrap().oversight_notice, Some(notice));
    file["oversight_notice_path"] = json!(7);
    std::fs::write(&path, file.to_string()).unwrap();
    assert!(load_config(&path).is_err());
}

#[test]
fn validator_accepts_schema_valid_variants_and_counts_code_points() {
    let notice: Value = serde_json::from_slice(NOTICE).unwrap();
    let with = |variant: Value| {
        let mut changed = notice.clone();
        for (key, value) in variant.as_object().unwrap() {
            changed[key] = value.clone();
        }
        serde_json::to_vec(&changed).unwrap()
    };
    for variant in [
        json!({"retention_days": null, "not_disclosed": []}),
        json!({"retention_days": 30.0}),
        json!({"retention_days": 36500}),
        json!({"coverage": "\u{e9}".repeat(280), "contact": "\u{e9}".repeat(120)}),
    ] {
        assert!(
            crate::validate::oversight_notice_valid(&with(variant.clone())),
            "{variant}"
        );
    }
    for variant in [
        json!({"retention_days": true}),
        json!({"retention_days": 36501}),
        json!({"coverage": "x".repeat(281)}),
        json!({"contact": 7}),
        json!({"categories": "action_log"}),
        json!({"not_disclosed": ["thresholds", "thresholds"]}),
        json!({"categories": [["action_log"]]}),
    ] {
        assert!(
            !crate::validate::oversight_notice_valid(&with(variant.clone())),
            "{variant}"
        );
    }
}
