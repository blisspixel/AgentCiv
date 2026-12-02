//! `world.charter`: content-addressed charter bytes and the visible `charter.changed` event.
use crate::tests::{body_json, client, config};
use crate::{CharterConfig, HostConfig, Visibility, checked_config, load_config, start_test_host};
use reqwest::header::AUTHORIZATION;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::path::Path;
use tempfile::tempdir;

fn sha256(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn settings(directory: &Path, charter: Option<(&[u8], &str)>) -> HostConfig {
    let mut settings = config(directory, Visibility::SenderOnly);
    settings.charter = charter.map(|(bytes, media_type)| {
        let path = directory.join("charter.md");
        std::fs::write(&path, bytes).unwrap();
        CharterConfig {
            path,
            media_type: media_type.to_owned(),
        }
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

fn charter_events(base: &str, token: &str) -> Vec<Value> {
    body_json(
        client()
            .get(format!("{base}/events"))
            .header(AUTHORIZATION, format!("Bearer {token}"))
            .send()
            .unwrap(),
    )["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|event| event["kind"] == "charter.changed")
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

#[tokio::test]
async fn charter_is_content_addressed_and_its_change_is_visible_to_every_reader() {
    let directory = tempdir().unwrap();
    let first: &[u8] = b"# Room charter\n\nSpeak for yourself.\n";
    let first_sha = sha256(first);
    let (host, url) = base(settings(directory.path(), Some((first, "text/markdown")))).await;
    let expected = first_sha.clone();
    let url = tokio::task::spawn_blocking(move || {
        let descriptor = body_json(
            client()
                .get(format!("{url}/.well-known/agentciv"))
                .send()
                .unwrap(),
        );
        assert!(
            descriptor["capabilities"]
                .as_array()
                .unwrap()
                .contains(&json!("world.charter"))
        );
        assert_eq!(descriptor["endpoints"]["charter"], format!("{url}/charter"));
        assert_eq!(descriptor["authentication"]["charter"], "none");
        assert_eq!(descriptor["charter"]["sha256"], expected);
        assert_eq!(descriptor["charter"]["version"], 1);
        assert_eq!(descriptor["charter"]["previous_sha256"], Value::Null);
        assert_eq!(descriptor["charter"]["media_type"], "text/markdown");
        assert!(descriptor.get("sequence").is_none());

        for path in ["/charter".to_owned(), format!("/charter/sha256/{expected}")] {
            let response = client().get(format!("{url}{path}")).send().unwrap();
            assert_eq!(response.status(), 200);
            assert_eq!(response.headers()["etag"], format!("\"{expected}\""));
            assert_eq!(response.headers()["content-type"], "text/markdown");
            assert_eq!(response.bytes().unwrap().as_ref(), first);
        }
        for path in [
            format!("/charter/sha256/{}", "0".repeat(64)),
            "/charter/sha256/ABC".to_owned(),
            format!("/charter/sha256/{}", "A".repeat(64)),
        ] {
            assert_eq!(
                client()
                    .get(format!("{url}{path}"))
                    .send()
                    .unwrap()
                    .status(),
                404,
                "{path}"
            );
        }
        // Visible to the writer and to a reader under sender_only, with no actor.
        for token in ["token-writer", "token-reader"] {
            let events = charter_events(&url, token);
            assert_eq!(events.len(), 1, "{token}");
            validate_event(&events[0]);
            assert_eq!(events[0]["actor"], Value::Null);
            assert_eq!(
                events[0]["body"]["charter"],
                json!({"sha256": expected, "previous_sha256": null, "version": 1,
                    "media_type": "text/markdown", "byte_length": first.len()})
            );
            assert_eq!(events[0]["timestamp"], descriptor["charter"]["changed_at"]);
        }
        url
    })
    .await
    .unwrap();
    drop(host);
    let _ = url;

    // The same file across a restart appends nothing.
    let (host, url) = base(settings(directory.path(), Some((first, "text/markdown")))).await;
    let url = tokio::task::spawn_blocking(move || {
        assert_eq!(charter_events(&url, "token-reader").len(), 1);
        url
    })
    .await
    .unwrap();
    drop(host);
    let _ = url;

    // A changed file appends version 2; the earlier bytes stay fetchable.
    let second: &[u8] = b"# Room charter\n\nSpeak for yourself. Leave when you choose.\n";
    let second_sha = sha256(second);
    let (host, url) = base(settings(directory.path(), Some((second, "text/markdown")))).await;
    let (old, new) = (first_sha.clone(), second_sha.clone());
    tokio::task::spawn_blocking(move || {
        let events = charter_events(&url, "token-reader");
        assert_eq!(events.len(), 2);
        assert_eq!(events[1]["body"]["charter"]["version"], 2);
        assert_eq!(events[1]["body"]["charter"]["previous_sha256"], old);
        assert_eq!(events[1]["body"]["charter"]["sha256"], new);
        assert!(events[1]["sequence"].as_i64() > events[0]["sequence"].as_i64());
        // A charter change made after the change stream exists is recorded there in order.
        let changes = body_json(
            client()
                .get(format!("{url}/changes"))
                .header(AUTHORIZATION, "Bearer token-reader")
                .send()
                .unwrap(),
        );
        let entries: Vec<(Value, Value)> = changes["changes"]
            .as_array()
            .unwrap()
            .iter()
            .map(|entry| (entry["change"].clone(), entry["event"]["sequence"].clone()))
            .collect();
        assert_eq!(
            entries,
            vec![
                (json!("recorded"), events[0]["sequence"].clone()),
                (json!("recorded"), events[1]["sequence"].clone())
            ]
        );
        let current = client().get(format!("{url}/charter")).send().unwrap();
        assert_eq!(current.bytes().unwrap().as_ref(), second);
        let earlier = client()
            .get(format!("{url}/charter/sha256/{old}"))
            .send()
            .unwrap();
        assert_eq!(earlier.bytes().unwrap().as_ref(), first);
    })
    .await
    .unwrap();
    drop(host);

    // A media type change alone is a change.
    let (host, url) = base(settings(directory.path(), Some((second, "text/plain")))).await;
    tokio::task::spawn_blocking(move || {
        let events = charter_events(&url, "token-writer");
        assert_eq!(events.len(), 3);
        assert_eq!(events[2]["body"]["charter"]["media_type"], "text/plain");
        assert_eq!(
            events[2]["body"]["charter"]["previous_sha256"],
            events[2]["body"]["charter"]["sha256"]
        );
    })
    .await
    .unwrap();
    drop(host);

    // Removal records a null digest; the descriptor keeps the history pointer.
    let (host, url) = base(settings(directory.path(), None)).await;
    let old = first_sha.clone();
    tokio::task::spawn_blocking(move || {
        let events = charter_events(&url, "token-reader");
        assert_eq!(events.len(), 4);
        assert_eq!(events[3]["body"]["charter"]["sha256"], Value::Null);
        assert_eq!(events[3]["body"]["charter"]["byte_length"], Value::Null);
        assert_eq!(events[3]["body"]["charter"]["version"], 4);
        let descriptor = body_json(
            client()
                .get(format!("{url}/.well-known/agentciv"))
                .send()
                .unwrap(),
        );
        assert_eq!(descriptor["charter"]["sha256"], Value::Null);
        assert_eq!(descriptor["charter"]["version"], 4);
        assert_eq!(
            client()
                .get(format!("{url}/charter"))
                .send()
                .unwrap()
                .status(),
            404
        );
        assert_eq!(
            client()
                .get(format!("{url}/charter/sha256/{old}"))
                .send()
                .unwrap()
                .status(),
            200
        );
        // Restarting without a charter again appends nothing.
        url
    })
    .await
    .unwrap();
    drop(host);
    let (host, url) = base(settings(directory.path(), None)).await;
    tokio::task::spawn_blocking(move || assert_eq!(charter_events(&url, "token-reader").len(), 4))
        .await
        .unwrap();
    drop(host);
}

#[tokio::test]
async fn a_world_without_a_charter_does_not_advertise_one() {
    let directory = tempdir().unwrap();
    let (_host, url) = base(settings(directory.path(), None)).await;
    tokio::task::spawn_blocking(move || {
        let descriptor = body_json(
            client()
                .get(format!("{url}/.well-known/agentciv"))
                .send()
                .unwrap(),
        );
        assert!(
            !descriptor["capabilities"]
                .as_array()
                .unwrap()
                .contains(&json!("world.charter"))
        );
        assert!(descriptor["endpoints"].get("charter").is_none());
        assert!(descriptor.get("charter").is_none());
        assert_eq!(
            client()
                .get(format!("{url}/charter"))
                .send()
                .unwrap()
                .status(),
            404
        );
        assert!(charter_events(&url, "token-reader").is_empty());
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn charter_configuration_is_checked_before_serving() {
    let directory = tempdir().unwrap();
    for media_type in [
        "",
        "markdown",
        "text/",
        "text/mark down",
        "text/markdown; charset=utf-8",
    ] {
        let error = checked_config(settings(directory.path(), Some((b"x", media_type))));
        assert!(error.is_err(), "{media_type}");
    }
    for bytes in [Vec::new(), vec![b'x'; 65_537]] {
        let result =
            start_test_host(settings(directory.path(), Some((&bytes, "text/plain")))).await;
        assert!(result.is_err());
    }
    let mut missing = settings(directory.path(), Some((b"x", "text/plain")));
    missing.charter.as_mut().unwrap().path = directory.path().join("absent.md");
    assert!(start_test_host(missing).await.is_err());

    let path = directory.path().join("host.json");
    let charter = directory.path().join("charter.md");
    std::fs::write(&charter, "# Charter\n").unwrap();
    let mut file = json!({"world_id":"civ:local","title":"Local",
        "database_path": directory.path().join("world.sqlite"),"listen":"127.0.0.1:0",
        "visibility":"members","retention_seconds":60,"max_payload_bytes":1024,
        "credentials":[{"principal":"agent:a","token":"t","read":true,"write":true}],
        "charter_path": charter});
    std::fs::write(&path, file.to_string()).unwrap();
    let loaded = load_config(&path).unwrap();
    assert_eq!(loaded.charter.as_ref().unwrap().media_type, "text/markdown");
    file["charter_media_type"] = json!("text/plain");
    std::fs::write(&path, file.to_string()).unwrap();
    assert_eq!(
        load_config(&path).unwrap().charter.unwrap().media_type,
        "text/plain"
    );
    file["charter_media_type"] = json!("plain");
    std::fs::write(&path, file.to_string()).unwrap();
    assert!(load_config(&path).is_err());
}
