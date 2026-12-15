//! `world.autonomy_case`: one operator-stated scope-specific autonomy case, identical bytes for
//! every reader, content-addressed history, visible `autonomy_case.changed` operator events, and
//! startup refusal of inadmissible cases.
use crate::tests::{body_json, client, config};
use crate::{
    AUTONOMY_CASE_INVALID, Credential, HostConfig, HostError, Visibility, load_config,
    start_test_host,
};
use reqwest::header::AUTHORIZATION;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use tempfile::tempdir;

const CASE: &[u8] = include_bytes!("../../../conformance/fixtures/valid/autonomy-case.json");
const SECOND: &[u8] = br#"{"format":"agentciv-autonomy-case/0.1-draft","scope":"activity:read-archive/local","argument":"inability","actions":[{"name":"read_only_query","t_irreversible_s":0}],"t_detect_s":300,"t_recover_s":300,"evidence":[{"kind":"capability_measurement","context":"disclosed_test","ref":"sha256:fedcba9876543210fedcba9876543210fedcba9876543210fedcba9876543210"}],"defeaters":["sandbox_escape"],"review_on_change":true,"grants":"nothing"}"#;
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

fn settings(directory: &Path, case: Option<&[u8]>) -> HostConfig {
    let mut settings = config(directory, Visibility::SenderOnly);
    settings.credentials.push(Credential {
        principal: "agent:peer".to_owned(),
        token: Some("token-peer".to_owned()),
        read: true,
        write: true,
    });
    settings.autonomy_case = case.map(|bytes| {
        let path = directory.join("autonomy-case.json");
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

fn case_events(base: &str, token: &str) -> Vec<Value> {
    body_json(get(&format!("{base}/events"), Some(token)))["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|event| event["kind"] == "autonomy_case.changed")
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

fn assert_constant(url: &str, expected: &[u8]) {
    let digest = sha256(expected);
    let mut pointers = Vec::new();
    for token in READERS {
        let response = get(&format!("{url}/autonomy-case"), token);
        assert_eq!(response.status(), 200, "{token:?}");
        assert_eq!(response.headers()["etag"], format!("\"{digest}\""));
        assert_eq!(response.headers()["content-type"], "application/json");
        assert_eq!(response.headers()["cache-control"], "no-cache");
        assert_eq!(response.bytes().unwrap().as_ref(), expected, "{token:?}");
        let descriptor = body_json(get(&format!("{url}/.well-known/agentciv"), token));
        assert_eq!(descriptor["autonomy_case"]["sha256"], digest);
        pointers.push(descriptor["autonomy_case"].clone());
    }
    assert!(pointers.windows(2).all(|pair| pair[0] == pair[1]));
}

#[tokio::test]
async fn autonomy_case_is_constant_for_every_reader_and_its_history_is_visible() {
    let directory = tempdir().unwrap();
    let first_sha = sha256(CASE);
    let (host, url) = base(settings(directory.path(), Some(CASE))).await;
    let expected = first_sha.clone();
    tokio::task::spawn_blocking(move || {
        let descriptor = body_json(get(&format!("{url}/.well-known/agentciv"), None));
        assert!(
            descriptor["capabilities"]
                .as_array()
                .unwrap()
                .contains(&json!("world.autonomy_case"))
        );
        assert_eq!(
            descriptor["endpoints"]["autonomy_case"],
            format!("{url}/autonomy-case")
        );
        assert_eq!(descriptor["authentication"]["autonomy_case"], "none");
        assert_eq!(descriptor["autonomy_case"]["version"], 1);
        assert_eq!(descriptor["autonomy_case"]["previous_sha256"], Value::Null);
        assert!(descriptor["autonomy_case"].get("media_type").is_none());
        assert_constant(&url, CASE);
        let addressed = get(&format!("{url}/autonomy-case/sha256/{expected}"), None);
        assert_eq!(addressed.status(), 200);
        assert_eq!(
            addressed.headers()["cache-control"],
            "public, max-age=31536000, immutable"
        );
        assert_eq!(addressed.bytes().unwrap().as_ref(), CASE);
        for path in [
            format!("/autonomy-case/sha256/{}", "0".repeat(64)),
            format!("/autonomy-case/sha256/{}", "A".repeat(64)),
            "/autonomy-case/sha256/abc".to_owned(),
        ] {
            assert_eq!(get(&format!("{url}{path}"), None).status(), 404, "{path}");
        }
        for token in ["token-writer", "token-reader", "token-peer"] {
            let events = case_events(&url, token);
            assert_eq!(events.len(), 1, "{token}");
            validate_event(&events[0]);
            assert_eq!(events[0]["actor"], Value::Null);
            assert_eq!(
                events[0]["body"]["autonomy_case"],
                json!({
                    "sha256": expected,
                    "previous_sha256": null,
                    "version": 1,
                    "byte_length": CASE.len()
                })
            );
            assert_eq!(
                events[0]["timestamp"],
                descriptor["autonomy_case"]["changed_at"]
            );
        }
    })
    .await
    .unwrap();
    drop(host);

    // Restarting with identical bytes appends nothing.
    let (host, url) = base(settings(directory.path(), Some(CASE))).await;
    tokio::task::spawn_blocking(move || {
        assert_eq!(case_events(&url, "token-reader").len(), 1);
    })
    .await
    .unwrap();
    drop(host);

    // Updating to an inability case appends version 2; version 1 remains fetchable by digest.
    let second_sha = sha256(SECOND);
    let (host, url) = base(settings(directory.path(), Some(SECOND))).await;
    let (old, new) = (first_sha.clone(), second_sha.clone());
    tokio::task::spawn_blocking(move || {
        assert_constant(&url, SECOND);
        let events = case_events(&url, "token-peer");
        assert_eq!(events.len(), 2);
        assert_eq!(events[1]["body"]["autonomy_case"]["version"], 2);
        assert_eq!(events[1]["body"]["autonomy_case"]["previous_sha256"], old);
        assert_eq!(events[1]["body"]["autonomy_case"]["sha256"], new);
        let earlier = get(
            &format!("{url}/autonomy-case/sha256/{old}"),
            Some("token-reader"),
        );
        assert_eq!(earlier.bytes().unwrap().as_ref(), CASE);
    })
    .await
    .unwrap();
    drop(host);

    // Removing the case records a null digest; earlier digests remain fetchable.
    let (host, url) = base(settings(directory.path(), None)).await;
    let (old, new) = (first_sha.clone(), second_sha.clone());
    tokio::task::spawn_blocking(move || {
        let events = case_events(&url, "token-reader");
        assert_eq!(events.len(), 3);
        validate_event(&events[2]);
        assert_eq!(
            events[2]["body"]["autonomy_case"],
            json!({"sha256": null, "previous_sha256": new, "version": 3, "byte_length": null})
        );
        for token in READERS {
            let descriptor = body_json(get(&format!("{url}/.well-known/agentciv"), token));
            assert_eq!(descriptor["autonomy_case"]["sha256"], Value::Null);
            assert_eq!(descriptor["autonomy_case"]["version"], 3);
            assert_eq!(get(&format!("{url}/autonomy-case"), token).status(), 404);
        }
        assert_eq!(
            get(&format!("{url}/autonomy-case/sha256/{old}"), None).status(),
            200
        );
    })
    .await
    .unwrap();
    drop(host);
}

#[tokio::test]
async fn a_world_without_an_autonomy_case_does_not_advertise_one() {
    let directory = tempdir().unwrap();
    let (_host, url) = base(settings(directory.path(), None)).await;
    tokio::task::spawn_blocking(move || {
        let descriptor = body_json(get(&format!("{url}/.well-known/agentciv"), None));
        assert!(
            !descriptor["capabilities"]
                .as_array()
                .unwrap()
                .contains(&json!("world.autonomy_case"))
        );
        assert!(descriptor["endpoints"].get("autonomy_case").is_none());
        assert!(descriptor["authentication"].get("autonomy_case").is_none());
        assert!(descriptor.get("autonomy_case").is_none());
        assert_eq!(get(&format!("{url}/autonomy-case"), None).status(), 404);
        assert!(case_events(&url, "token-reader").is_empty());
    })
    .await
    .unwrap();
}

fn refusal(result: Result<crate::TestHost, HostError>) -> String {
    match result {
        Err(HostError::Config(detail)) => detail,
        Err(error) => panic!("unexpected host error: {error}"),
        Ok(_) => panic!("host started with an inadmissible autonomy case"),
    }
}

#[tokio::test]
async fn an_inadmissible_autonomy_case_refuses_startup_with_one_fixed_error_and_records_nothing() {
    let directory = tempdir().unwrap();
    let mut invalid = Vec::new();
    let fixtures = root().join("conformance/fixtures/invalid/autonomy-case");
    for entry in std::fs::read_dir(fixtures).unwrap() {
        invalid.push(std::fs::read(entry.unwrap().path()).unwrap());
    }
    assert!(invalid.len() >= 10);

    // Semantic admissibility failures beyond JSON Schema:
    // 1. Control inequality equality (t_irreversible_s == t_detect_s + t_recover_s)
    // 2. Control inequality violation (t_irreversible_s < t_detect_s + t_recover_s)
    // 3. Duplicate action names
    let valid_json: Value = serde_json::from_slice(CASE).unwrap();
    let mut equal_bound = valid_json.clone();
    equal_bound["actions"][0]["t_irreversible_s"] = json!(1500);
    let mut below_bound = valid_json.clone();
    below_bound["actions"][0]["t_irreversible_s"] = json!(1499);
    let mut dup_actions = valid_json.clone();
    dup_actions["actions"] = json!([
        {"name": "append_draft", "t_irreversible_s": 7200},
        {"name": "append_draft", "t_irreversible_s": 7300}
    ]);

    let text = String::from_utf8(CASE.to_vec()).unwrap();
    let mut padded = text.trim_end().to_owned();
    padded.push_str(&" ".repeat(8193 - padded.len()));
    invalid.extend([
        serde_json::to_vec(&equal_bound).unwrap(),
        serde_json::to_vec(&below_bound).unwrap(),
        serde_json::to_vec(&dup_actions).unwrap(),
        padded.into_bytes(),
        Vec::new(),
        b"not json".to_vec(),
        b"[]".to_vec(),
        text.replacen('{', "{\"scope\":\"other\",", 1).into_bytes(),
        [&[0xef, 0xbb, 0xbf][..], CASE].concat(),
    ]);
    for bytes in &invalid {
        let detail = refusal(start_test_host(settings(directory.path(), Some(bytes))).await);
        assert_eq!(detail, AUTONOMY_CASE_INVALID, "{bytes:?}");
    }

    // Exact 8192-byte cap is accepted.
    let mut exact = text.trim_end().to_owned();
    exact.push_str(&" ".repeat(8192 - exact.len()));
    let (host, url) = base(settings(directory.path(), Some(exact.as_bytes()))).await;
    tokio::task::spawn_blocking(move || {
        let response = get(&format!("{url}/autonomy-case"), None);
        assert_eq!(response.bytes().unwrap().len(), 8192);
        assert_eq!(case_events(&url, "token-writer").len(), 1);
    })
    .await
    .unwrap();
    drop(host);

    // Missing file and invalid start in a fresh world record nothing.
    let fresh = tempdir().unwrap();
    let mut missing = settings(fresh.path(), None);
    missing.autonomy_case = Some(fresh.path().join("absent.json"));
    assert_eq!(
        refusal(start_test_host(missing).await),
        "autonomy case file could not be read"
    );
    let refused = settings(fresh.path(), Some(b"{}"));
    assert_eq!(
        refusal(start_test_host(refused).await),
        AUTONOMY_CASE_INVALID
    );
    let (host, url) = base(settings(fresh.path(), None)).await;
    tokio::task::spawn_blocking(move || {
        assert!(case_events(&url, "token-reader").is_empty());
    })
    .await
    .unwrap();
    drop(host);
}

#[test]
fn configuration_file_names_the_autonomy_case_path() {
    let directory = tempdir().unwrap();
    let path = directory.path().join("host.json");
    let case_path = directory.path().join("autonomy-case.json");
    let mut file = json!({"world_id":"civ:local","title":"Local",
        "database_path": directory.path().join("world.sqlite"),"listen":"127.0.0.1:0",
        "visibility":"members","retention_seconds":60,"max_payload_bytes":1024,
        "credentials":[{"principal":"agent:a","token":"t","read":true,"write":true}]});
    std::fs::write(&path, file.to_string()).unwrap();
    assert!(load_config(&path).unwrap().autonomy_case.is_none());
    file["autonomy_case_path"] = json!(case_path);
    std::fs::write(&path, file.to_string()).unwrap();
    assert_eq!(load_config(&path).unwrap().autonomy_case, Some(case_path));
    file["autonomy_case_path"] = json!(7);
    std::fs::write(&path, file.to_string()).unwrap();
    assert!(load_config(&path).is_err());
}

#[test]
fn validator_enforces_reversibility_inequality_and_accepts_integral_floats() {
    let mut valid: Value = serde_json::from_slice(CASE).unwrap();
    valid["t_detect_s"] = json!(900.0);
    valid["t_recover_s"] = json!(600.0);
    valid["actions"][0]["t_irreversible_s"] = json!(1501.0);
    assert!(crate::validate::autonomy_case_valid(
        &serde_json::to_vec(&valid).unwrap()
    ));

    valid["actions"][0]["t_irreversible_s"] = json!(1500.0);
    assert!(!crate::validate::autonomy_case_valid(
        &serde_json::to_vec(&valid).unwrap()
    ));

    // Inability argument does not require t_irreversible_s > t_detect_s + t_recover_s.
    assert!(crate::validate::autonomy_case_valid(SECOND));
}
