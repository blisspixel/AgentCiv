//! `collaboration.basis`: a stated checkpoint basis is verified only where checkpoints exist.
use crate::tests::{body_json, client, config, problem_code};
use crate::{Credential, Visibility, start_test_host};
use reqwest::header::{AUTHORIZATION, CONTENT_TYPE};
use serde_json::{Value, json};
use tempfile::tempdir;

fn post(base: &str, token: &str, raw: &str) -> reqwest::blocking::Response {
    client()
        .post(format!("{base}/collaborate"))
        .header(AUTHORIZATION, format!("Bearer {token}"))
        .header(CONTENT_TYPE, "application/json")
        .body(raw.to_owned())
        .send()
        .unwrap()
}

fn revision(id: &str, from: &str, basis: &Value) -> Value {
    json!({"protocol_version":"0.1-draft","type":"artifact_revision","id":id,
        "artifact_id":format!("artifact:{id}"),"world":"civ:local","from":from,"to":["agent:reader"],
        "media_type":"text/markdown","body":{"text":"A digest of the permitted history."},"basis":basis})
}

fn history(base: &str) -> Vec<Value> {
    body_json(
        client()
            .get(format!("{base}/events"))
            .header(AUTHORIZATION, "Bearer token-writer")
            .send()
            .unwrap(),
    )["events"]
        .as_array()
        .unwrap()
        .clone()
}

fn checkpoint(base: &str) -> Value {
    body_json(
        client()
            .get(format!("{base}/checkpoint"))
            .header(AUTHORIZATION, "Bearer token-writer")
            .send()
            .unwrap(),
    )
}

async fn start(visibility: Visibility) -> (crate::TestHost, String, tempfile::TempDir) {
    let directory = tempdir().unwrap();
    let mut settings = config(directory.path(), visibility);
    settings.credentials.push(Credential {
        principal: "agent:peer".into(),
        token: Some("token-peer".to_owned()),
        read: true,
        write: true,
    });
    let host = start_test_host(settings).await.unwrap();
    let base = host
        .discovery
        .trim_end_matches("/.well-known/agentciv")
        .to_owned();
    (host, base, directory)
}

#[tokio::test]
async fn members_world_verifies_a_basis_against_its_log() {
    let (_host, base, _directory) = start(Visibility::Members).await;
    tokio::task::spawn_blocking(move || {
        let descriptor = body_json(client().get(format!("{base}/.well-known/agentciv")).send().unwrap());
        assert!(
            descriptor["capabilities"]
                .as_array()
                .unwrap()
                .contains(&json!("collaboration.basis"))
        );
        let seed = json!({"protocol_version":"0.1-draft","type":"artifact_revision","id":"seed",
            "artifact_id":"artifact:seed","world":"civ:local","from":"agent:abc123","to":["agent:reader"],
            "media_type":"application/json","body":{}});
        assert_eq!(post(&base, "token-writer", &seed.to_string()).status(), 200);
        let early = checkpoint(&base);
        let basis = json!({"checkpoint_root_sha256": early["root_hash_sha256"], "max_sequence": early["tree_size"]});

        let first = revision("digest-1", "agent:abc123", &basis);
        let response = post(&base, "token-writer", &first.to_string());
        assert_eq!(response.status(), 200);
        let receipt = body_json(response);
        let stored = history(&base)
            .into_iter()
            .find(|event| event["id"] == receipt["event_id"])
            .unwrap();
        assert_eq!(stored["body"]["artifact_revision"]["basis"], basis);

        // A second digest over the same, now older, basis is just as valid.
        let second = revision("digest-2", "agent:peer", &basis);
        assert_eq!(post(&base, "token-peer", &second.to_string()).status(), 200);

        let before = history(&base);
        let mut wrong = basis.clone();
        wrong["checkpoint_root_sha256"] = json!("0".repeat(64));
        let mut future = basis.clone();
        future["max_sequence"] = json!(early["tree_size"].as_u64().unwrap() + 1000);
        for (index, bad) in [wrong, future].iter().enumerate() {
            assert_eq!(
                problem_code(post(&base, "token-writer", &revision(&format!("bad-{index}"), "agent:abc123", bad).to_string())),
                (422, "unknown_basis".into())
            );
        }
        // A root valid at another size does not match this size.
        let current = checkpoint(&base);
        let mut shifted = basis.clone();
        shifted["checkpoint_root_sha256"] = current["root_hash_sha256"].clone();
        assert_eq!(
            problem_code(post(&base, "token-writer", &revision("bad-shift", "agent:abc123", &shifted).to_string())),
            (422, "unknown_basis".into())
        );
        assert_eq!(history(&base), before);
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn restricted_worlds_store_a_basis_as_a_claim_and_all_worlds_check_syntax() {
    let (_host, base, _directory) = start(Visibility::Addressed).await;
    tokio::task::spawn_blocking(move || {
        // No checkpoint is published here, so any well-formed basis is the author's claim.
        let claim = json!({"checkpoint_root_sha256": "0".repeat(64), "max_sequence": 9000});
        assert_eq!(
            post(
                &base,
                "token-writer",
                &revision("claim", "agent:abc123", &claim).to_string()
            )
            .status(),
            200
        );
        let before = history(&base);
        let root = "a".repeat(64);
        for (index, bad) in [
            json!({"checkpoint_root_sha256": root.to_uppercase(), "max_sequence": 1}),
            json!({"checkpoint_root_sha256": "abc", "max_sequence": 1}),
            json!({"checkpoint_root_sha256": root, "max_sequence": 0}),
            json!({"checkpoint_root_sha256": root, "max_sequence": 1, "extra": true}),
            json!({"checkpoint_root_sha256": root}),
            json!("basis"),
        ]
        .iter()
        .enumerate()
        {
            assert_eq!(
                problem_code(post(
                    &base,
                    "token-writer",
                    &revision(&format!("malformed-{index}"), "agent:abc123", bad).to_string()
                )),
                (422, "invalid_record".into()),
                "{bad}"
            );
        }
        let spelled = revision(
            "spelled",
            "agent:abc123",
            &json!({"checkpoint_root_sha256": root, "max_sequence": "ONE"}),
        )
        .to_string()
        .replace("\"ONE\"", "1.0");
        assert_eq!(
            problem_code(post(&base, "token-writer", &spelled)),
            (422, "invalid_record".into())
        );
        assert_eq!(history(&base), before);
    })
    .await
    .unwrap();
}
