//! The `fetch-peers` and `peers` commands: usage, fixed diagnostics, the rollback cache file,
//! and offline review of a saved view. Graph behavior is tested in the library.

use serde_json::{Value, json};
use std::fs;
use std::net::TcpListener;
use std::process::{Command, Output};
use tempfile::TempDir;

fn invoke(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_agentciv-reader"))
        .args(args)
        .output()
        .unwrap()
}

fn closed_origin() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    format!("http://{}", listener.local_addr().unwrap())
}

#[test]
fn usage_names_the_peer_commands_and_refuses_wrong_arity() {
    let help = String::from_utf8(invoke(&["--help"]).stdout).unwrap();
    assert!(help.contains("fetch-peers PEER_CONFIG [CACHE]"));
    assert!(help.contains("peers PEER_CONFIG PEER_VIEW [CACHE]"));
    assert!(help.lines().all(|line| line.chars().count() <= 80));
    for args in [
        vec!["peers", "config"],
        vec!["fetch-peers"],
        vec!["fetch-peers", "a", "b", "c"],
        vec!["peers", "a", "b", "c", "d"],
    ] {
        let result = invoke(&args);
        assert_eq!(result.status.code(), Some(2), "{args:?}");
        let failure: Value = serde_json::from_slice(&result.stderr).unwrap();
        assert_eq!(failure["code"], "usage");
    }
}

#[test]
fn an_unreachable_seed_is_reported_and_the_saved_view_reviews_offline() {
    let directory = TempDir::new().unwrap();
    let config = directory.path().join("peers.config.json");
    let cache = directory.path().join("peers.cache.json");
    let origin = closed_origin();
    // Windows reports a refused loopback connection only after about two seconds.
    let budgets = json!({"seconds": 30, "request_seconds": 10});
    fs::write(
        &config,
        json!({"seeds": [{"origin": origin}], "budgets": budgets}).to_string(),
    )
    .unwrap();
    let fetched = invoke(&[
        "fetch-peers",
        config.to_str().unwrap(),
        cache.to_str().unwrap(),
    ]);
    assert!(fetched.status.success(), "{fetched:?}");
    let view: Value = serde_json::from_slice(&fetched.stdout).unwrap();
    assert_eq!(view["format"], "agentciv-peer-view/0.1-example");
    assert_eq!(view["source"], "network");
    assert_eq!(view["rooms"][0]["descriptor"]["code"], "transport_failed");
    assert_eq!(view["observation"]["fetches"][0]["outcome"], "failed");
    let written: Value = serde_json::from_slice(&fs::read(&cache).unwrap()).unwrap();
    assert_eq!(written["format"], "agentciv-peer-cache/0.1-example");
    assert_eq!(written["publishers"], json!([]));

    let saved = directory.path().join("peers.view.json");
    fs::write(&saved, &fetched.stdout).unwrap();
    let reviewed = invoke(&["peers", config.to_str().unwrap(), saved.to_str().unwrap()]);
    assert!(reviewed.status.success());
    let review: Value = serde_json::from_slice(&reviewed.stdout).unwrap();
    assert_eq!(review["source"], "saved_observation");
    assert_eq!(review["rooms"], view["rooms"]);
    let with_cache = invoke(&[
        "peers",
        config.to_str().unwrap(),
        saved.to_str().unwrap(),
        cache.to_str().unwrap(),
    ]);
    assert!(with_cache.status.success());
    assert_eq!(
        serde_json::from_slice::<Value>(&with_cache.stdout).unwrap()["report"]["rollback_cache"],
        "supplied"
    );

    // A view that no longer matches its own bytes is refused with a fixed code.
    let mut altered = view.clone();
    altered["rooms"][0]["score"] = json!(1);
    fs::write(&saved, altered.to_string()).unwrap();
    let refused = invoke(&["peers", config.to_str().unwrap(), saved.to_str().unwrap()]);
    assert_eq!(refused.status.code(), Some(1));
    assert!(refused.stdout.is_empty());
    let failure: Value = serde_json::from_slice(&refused.stderr).unwrap();
    assert_eq!(failure["code"], "invalid_peer_observation");
}

#[test]
fn invalid_inputs_fail_closed_and_leave_the_cache_alone() {
    let directory = TempDir::new().unwrap();
    let config = directory.path().join("peers.config.json");
    let cache = directory.path().join("peers.cache.json");
    let code = |output: &Output| -> String {
        assert_eq!(output.status.code(), Some(1));
        assert!(output.stdout.is_empty());
        let failure: Value = serde_json::from_slice(&output.stderr).unwrap();
        failure["code"].as_str().unwrap().to_owned()
    };
    fs::write(
        &config,
        json!({"seeds": [{"origin": "http://localhost:9"}]}).to_string(),
    )
    .unwrap();
    let args = [
        "fetch-peers",
        config.to_str().unwrap(),
        cache.to_str().unwrap(),
    ];
    assert_eq!(code(&invoke(&args)), "invalid_origin");
    assert!(!cache.exists());

    fs::write(
        &config,
        json!({"seeds": [{"origin": closed_origin()}]}).to_string(),
    )
    .unwrap();
    fs::write(&cache, "{\"format\": \"other\", \"publishers\": []}").unwrap();
    assert_eq!(code(&invoke(&args)), "invalid_peer_cache");
    assert_eq!(
        fs::read_to_string(&cache).unwrap(),
        "{\"format\": \"other\", \"publishers\": []}"
    );
    let missing = directory.path().join("absent.json");
    assert_eq!(
        code(&invoke(&["fetch-peers", missing.to_str().unwrap()])),
        "input_unavailable"
    );
    assert_eq!(
        code(&invoke(&[
            "peers",
            config.to_str().unwrap(),
            missing.to_str().unwrap()
        ])),
        "input_unavailable"
    );
}
