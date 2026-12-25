use std::path::Path;
use std::time::{Duration, Instant};

use agentciv_host::{Credential, HostConfig, Resources, Visibility, start_test_host};
use reqwest::Client;
use serde_json::{Value, json};
use tempfile::tempdir;

fn test_config(dir: &Path, visibility: Visibility, resources: Resources) -> HostConfig {
    HostConfig {
        world_id: "civ:watch-test".to_owned(),
        title: "Watch and Window".to_owned(),
        database_path: dir.join("world.sqlite"),
        listen: "127.0.0.1:0".parse().expect("loopback"),
        public_origin: None,
        visibility,
        retention_seconds: 600,
        max_payload_bytes: 8192,
        credentials: vec![
            Credential {
                principal: "agent:alice".to_owned(),
                token: Some("token-alice".to_owned()),
                read: true,
                write: true,
            },
            Credential {
                principal: "agent:bob".to_owned(),
                token: Some("token-bob".to_owned()),
                read: true,
                write: true,
            },
            Credential {
                principal: "agent:carol".to_owned(),
                token: Some("token-carol".to_owned()),
                read: true,
                write: true,
            },
            Credential {
                principal: "agent:writer".to_owned(),
                token: Some("token-writer-only".to_owned()),
                read: false,
                write: true,
            },
        ],
        signing_keys: Vec::new(),
        charter: None,
        oversight_notice: None,
        autonomy_case: None,
        planned_ending: None,
        discovery: Default::default(),
        checkpoint_signing_key: None,
        checkpoint_additional_keys: Vec::new(),
        enforce_expiry: false,
        activities: Vec::new(),
        attachments: None,
        enable_rooms: false,
        resources,
    }
}

async fn response_json(resp: reqwest::Response) -> Value {
    let text = resp.text().await.expect("response text");
    serde_json::from_str(&text).expect("response json")
}

struct Outbound<'a> {
    sender: &'a str,
    recipients: &'a [&'a str],
    id: &'a str,
    text: &'a str,
    topic: Option<&'a str>,
}

async fn submit_message(http: &Client, base: &str, token: &str, msg: Outbound<'_>) -> Value {
    let mut body = json!({ "text": msg.text });
    if let Some(topic_name) = msg.topic {
        body["topic"] = json!(topic_name);
    }
    let payload = serde_json::to_vec(&json!({
        "protocol_version": "0.1-draft",
        "type": "message",
        "id": msg.id,
        "world": "civ:watch-test",
        "from": msg.sender,
        "to": msg.recipients,
        "body": body,
    }))
    .expect("serialize message");
    let response = http
        .post(format!("{base}/submit"))
        .header("content-type", "application/json")
        .bearer_auth(token)
        .body(payload)
        .send()
        .await
        .expect("submit");
    assert_eq!(response.status(), 200);
    response_json(response).await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn watch_defaults_off_and_validates_bounds_privacy_and_cap() {
    let http = Client::builder()
        .timeout(Duration::from_secs(15))
        .build()
        .expect("client");

    // 1. Default config keeps events.watch off while advertising events.window.
    let dir_off = tempdir().expect("temp");
    let host_off = start_test_host(test_config(
        dir_off.path(),
        Visibility::Addressed,
        Resources::default(),
    ))
    .await
    .expect("start default host");
    let base_off = host_off.discovery.trim_end_matches("/.well-known/agentciv");
    let disc_off = response_json(
        http.get(&host_off.discovery)
            .send()
            .await
            .expect("discovery"),
    )
    .await;
    let caps_off = disc_off["capabilities"].as_array().expect("caps");
    assert!(!caps_off.contains(&json!("events.watch")));
    assert!(caps_off.contains(&json!("events.window")));
    assert!(disc_off["endpoints"].get("watch").is_none());
    assert_eq!(
        disc_off["endpoints"]["event_window"],
        json!(format!("{base_off}/events/window"))
    );
    assert_eq!(disc_off["limits"]["window_max_items"], json!(25));

    let disabled = http
        .get(format!("{base_off}/watch"))
        .bearer_auth("token-alice")
        .send()
        .await
        .expect("disabled watch");
    assert_eq!(disabled.status(), 404);
    let disabled_body = response_json(disabled).await;
    assert_eq!(disabled_body["code"], json!("not_found"));
    drop(host_off);

    // 2. Opt-in watch config.
    let dir = tempdir().expect("temp");
    let resources: Resources = serde_json::from_value(json!({
        "watch": true,
        "watch_max_wait_seconds": 5,
        "watch_max_per_principal": 2
    }))
    .expect("resources");
    let host = start_test_host(test_config(dir.path(), Visibility::Addressed, resources))
        .await
        .expect("start watch host");
    let base = host
        .discovery
        .trim_end_matches("/.well-known/agentciv")
        .to_owned();
    let disc = response_json(http.get(&host.discovery).send().await.expect("discovery")).await;
    let caps = disc["capabilities"].as_array().expect("caps");
    assert!(caps.contains(&json!("events.watch")));
    assert_eq!(disc["endpoints"]["watch"], json!(format!("{base}/watch")));
    assert_eq!(disc["authentication"]["watch"], json!("bearer"));
    assert_eq!(disc["limits"]["watch_max_wait_seconds"], json!(5));
    assert_eq!(disc["limits"]["watch_max_per_principal"], json!(2));

    // Non-reader gets 403 forbidden.
    let forbidden = http
        .get(format!("{base}/watch"))
        .bearer_auth("token-writer-only")
        .send()
        .await
        .expect("forbidden");
    assert_eq!(forbidden.status(), 403);
    assert_eq!(response_json(forbidden).await["code"], json!("forbidden"));

    // Invalid query parameters return 400 invalid_cursor.
    for query in [
        "after_seq=-1",
        "wait_seconds=0",
        "wait_seconds=99",
        "after_seq=not-a-number",
    ] {
        let bad = http
            .get(format!("{base}/watch?{query}"))
            .bearer_auth("token-alice")
            .send()
            .await
            .expect("bad query");
        assert_eq!(bad.status(), 400, "query={query}");
        assert_eq!(response_json(bad).await["code"], json!("invalid_cursor"));
    }

    // Immediate wakeup when behind after_seq.
    let first = submit_message(
        &http,
        &base,
        "token-bob",
        Outbound {
            sender: "agent:bob",
            recipients: &["agent:alice"],
            id: "msg:watch-1",
            text: "hello alice",
            topic: Some("lobby"),
        },
    )
    .await;
    assert!(
        first["event_id"]
            .as_str()
            .expect("event_id")
            .starts_with("event:")
    );

    let immediate = response_json(
        http.get(format!("{base}/watch?after_seq=0&wait_seconds=5"))
            .bearer_auth("token-alice")
            .send()
            .await
            .expect("immediate"),
    )
    .await;
    assert_eq!(immediate["type"], json!("watch_wakeup"));
    assert_eq!(immediate["changed"], json!(true));
    assert_eq!(immediate["hint_only"], json!(true));
    assert_eq!(immediate["outside_systems"], json!("not_granted"));
    let seq1 = immediate["latest_visible_seq"].as_i64().expect("seq1");
    assert!(seq1 >= 1);

    // Live wakeup on /submit.
    let client_wait = http.clone();
    let watch_url = format!("{base}/watch?after_seq={seq1}&wait_seconds=5");
    let waiter = tokio::spawn(async move {
        let start = Instant::now();
        let resp = client_wait
            .get(&watch_url)
            .bearer_auth("token-alice")
            .send()
            .await
            .expect("wait watch");
        assert_eq!(resp.status(), 200);
        let body = response_json(resp).await;
        (start.elapsed(), body)
    });
    tokio::time::sleep(Duration::from_millis(120)).await;
    submit_message(
        &http,
        &base,
        "token-bob",
        Outbound {
            sender: "agent:bob",
            recipients: &["agent:alice"],
            id: "msg:watch-2",
            text: "second note",
            topic: Some("lobby"),
        },
    )
    .await;
    let (elapsed, woke) = waiter.await.expect("join waiter");
    assert!(
        elapsed < Duration::from_secs(3),
        "live wakeup took too long: {elapsed:?}"
    );
    assert_eq!(woke["changed"], json!(true));
    assert_eq!(woke["hint_only"], json!(true));
    let seq2 = woke["latest_visible_seq"].as_i64().expect("seq2");
    assert!(seq2 > seq1);

    // Live wakeup on /collaborate.
    let client_wait2 = http.clone();
    let watch_url2 = format!("{base}/watch?after_seq={seq2}&wait_seconds=5");
    let collab_waiter = tokio::spawn(async move {
        let start = Instant::now();
        let resp = client_wait2
            .get(&watch_url2)
            .bearer_auth("token-alice")
            .send()
            .await
            .expect("collab wait");
        assert_eq!(resp.status(), 200);
        let body = response_json(resp).await;
        (start.elapsed(), body)
    });
    tokio::time::sleep(Duration::from_millis(120)).await;
    let collab_body = serde_json::to_vec(&json!({
        "protocol_version": "0.1-draft",
        "type": "artifact_revision",
        "id": "collab:watch-1",
        "artifact_id": "artifact:notes",
        "world": "civ:watch-test",
        "from": "agent:bob",
        "to": ["agent:alice"],
        "media_type": "application/json",
        "body": {"text": "shared revision"}
    }))
    .expect("serialize collab");
    let collab_resp = http
        .post(format!("{base}/collaborate"))
        .header("content-type", "application/json")
        .bearer_auth("token-bob")
        .body(collab_body)
        .send()
        .await
        .expect("collaborate");
    assert_eq!(collab_resp.status(), 200);
    let (collab_elapsed, collab_woke) = collab_waiter.await.expect("join collab waiter");
    assert!(
        collab_elapsed < Duration::from_secs(3),
        "collab wakeup took too long: {collab_elapsed:?}"
    );
    assert_eq!(collab_woke["changed"], json!(true));
    let seq3 = collab_woke["latest_visible_seq"].as_i64().expect("seq3");
    assert!(seq3 > seq2);

    // Privacy silence: private Bob -> Carol message must NOT wake Alice.
    let client_silent = http.clone();
    let silent_url = format!("{base}/watch?after_seq={seq3}&wait_seconds=1");
    let silent_waiter = tokio::spawn(async move {
        let start = Instant::now();
        let resp = client_silent
            .get(&silent_url)
            .bearer_auth("token-alice")
            .send()
            .await
            .expect("silent wait");
        assert_eq!(resp.status(), 200);
        let body = response_json(resp).await;
        (start.elapsed(), body)
    });
    tokio::time::sleep(Duration::from_millis(100)).await;
    submit_message(
        &http,
        &base,
        "token-bob",
        Outbound {
            sender: "agent:bob",
            recipients: &["agent:carol"],
            id: "msg:private-bob-carol",
            text: "for carol only",
            topic: Some("secret"),
        },
    )
    .await;
    let (silent_elapsed, silent_body) = silent_waiter.await.expect("join silent");
    assert!(
        silent_elapsed >= Duration::from_millis(850),
        "watcher woke prematurely on hidden message: {silent_elapsed:?}"
    );
    assert_eq!(silent_body["changed"], json!(false));
    assert!(silent_body["latest_visible_seq"].is_null());
    assert_eq!(silent_body["hint_only"], json!(true));

    // Per-principal concurrent cap (max = 2) with 429 + Retry-After: 5.
    let mut holders = Vec::new();
    for _ in 0..2 {
        let c = http.clone();
        let u = format!("{base}/watch?after_seq=999999&wait_seconds=2");
        holders.push(tokio::spawn(async move {
            c.get(&u)
                .bearer_auth("token-alice")
                .send()
                .await
                .expect("holder")
        }));
    }
    tokio::time::sleep(Duration::from_millis(180)).await;
    let excess = http
        .get(format!("{base}/watch?after_seq=999999&wait_seconds=1"))
        .bearer_auth("token-alice")
        .send()
        .await
        .expect("excess");
    assert_eq!(excess.status(), 429);
    assert_eq!(excess.headers()["retry-after"], "5");
    let excess_body = response_json(excess).await;
    assert_eq!(excess_body["code"], json!("too_many_watchers"));

    // Separate principal (Bob) is unaffected by Alice's watcher cap.
    let bob_watch = http
        .get(format!("{base}/watch?after_seq=999999&wait_seconds=1"))
        .bearer_auth("token-bob")
        .send()
        .await
        .expect("bob watch");
    assert_eq!(bob_watch.status(), 200);

    for handle in holders {
        let held = handle.await.expect("join holder");
        assert_eq!(held.status(), 200);
    }

    // Once slots release, Alice can watch again.
    let recovered = http
        .get(format!("{base}/watch?after_seq=0&wait_seconds=1"))
        .bearer_auth("token-alice")
        .send()
        .await
        .expect("recovered");
    assert_eq!(recovered.status(), 200);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn event_window_isolates_audience_topic_bounds_and_anti_oracle_404() {
    let http = Client::builder()
        .timeout(Duration::from_secs(30))
        .build()
        .expect("client");
    let dir = tempdir().expect("temp");
    let host = start_test_host(test_config(
        dir.path(),
        Visibility::Addressed,
        Resources::default(),
    ))
    .await
    .expect("start host");
    let base = host
        .discovery
        .trim_end_matches("/.well-known/agentciv")
        .to_owned();

    // Seed 306 interleaved events across Alice<->Bob (alpha, beta) and Bob->Carol (alpha).
    let mut alpha_ids = Vec::new();
    let mut private_carol_id = String::new();
    for i in 0..306 {
        match i % 3 {
            0 => {
                let id = format!("msg:interleave:{i}");
                let text = format!("alpha-{i}");
                let receipt = submit_message(
                    &http,
                    &base,
                    "token-alice",
                    Outbound {
                        sender: "agent:alice",
                        recipients: &["agent:bob"],
                        id: &id,
                        text: &text,
                        topic: Some("alpha"),
                    },
                )
                .await;
                alpha_ids.push(receipt["event_id"].as_str().expect("id").to_owned());
            }
            1 => {
                let id = format!("msg:interleave:{i}");
                let text = format!("beta-{i}");
                submit_message(
                    &http,
                    &base,
                    "token-alice",
                    Outbound {
                        sender: "agent:alice",
                        recipients: &["agent:bob"],
                        id: &id,
                        text: &text,
                        topic: Some("beta"),
                    },
                )
                .await;
            }
            _ => {
                let id = format!("msg:interleave:{i}");
                let text = format!("carol-{i}");
                let receipt = submit_message(
                    &http,
                    &base,
                    "token-bob",
                    Outbound {
                        sender: "agent:bob",
                        recipients: &["agent:carol"],
                        id: &id,
                        text: &text,
                        topic: Some("alpha"),
                    },
                )
                .await;
                if private_carol_id.is_empty() {
                    private_carol_id = receipt["event_id"].as_str().expect("id").to_owned();
                }
            }
        }
    }
    assert_eq!(alpha_ids.len(), 102);

    let mid_idx = 50;
    let mid_id = &alpha_ids[mid_idx];
    let window_resp = http
        .get(format!("{base}/events/window?id={mid_id}&before=3&after=4"))
        .bearer_auth("token-alice")
        .send()
        .await
        .expect("window");
    assert_eq!(window_resp.status(), 200);
    let window = response_json(window_resp).await;
    assert_eq!(window["type"], json!("event_window"));
    assert_eq!(window["world"], json!("civ:watch-test"));
    assert_eq!(window["target_event_id"], json!(mid_id));
    assert_eq!(window["target"]["id"], json!(mid_id));
    assert_eq!(window["outside_systems"], json!("not_granted"));
    assert_eq!(window["has_more_before"], json!(true));
    assert_eq!(window["has_more_after"], json!(true));

    let before_ids: Vec<&str> = window["before"]
        .as_array()
        .expect("before")
        .iter()
        .map(|ev| ev["id"].as_str().expect("id"))
        .collect();
    let expected_before: Vec<&str> = alpha_ids[mid_idx - 3..mid_idx]
        .iter()
        .map(String::as_str)
        .collect();
    assert_eq!(before_ids, expected_before);

    let after_ids: Vec<&str> = window["after"]
        .as_array()
        .expect("after")
        .iter()
        .map(|ev| ev["id"].as_str().expect("id"))
        .collect();
    let expected_after: Vec<&str> = alpha_ids[mid_idx + 1..mid_idx + 5]
        .iter()
        .map(String::as_str)
        .collect();
    assert_eq!(after_ids, expected_after);

    // Zero-side bounds still report has_more_* accurately.
    let zero_side = response_json(
        http.get(format!("{base}/events/window?id={mid_id}&before=0&after=0"))
            .bearer_auth("token-bob")
            .send()
            .await
            .expect("zero side"),
    )
    .await;
    assert!(zero_side["before"].as_array().expect("b").is_empty());
    assert!(zero_side["after"].as_array().expect("a").is_empty());
    assert_eq!(zero_side["has_more_before"], json!(true));
    assert_eq!(zero_side["has_more_after"], json!(true));

    // Edge of history reports has_more_before == false.
    let first_alpha = &alpha_ids[0];
    let edge = response_json(
        http.get(format!(
            "{base}/events/window?id={first_alpha}&before=5&after=1"
        ))
        .bearer_auth("token-alice")
        .send()
        .await
        .expect("edge"),
    )
    .await;
    assert!(edge["before"].as_array().expect("b").is_empty());
    assert_eq!(edge["has_more_before"], json!(false));
    assert_eq!(edge["has_more_after"], json!(true));
    assert_eq!(edge["after"].as_array().expect("a").len(), 1);
    assert_eq!(edge["after"][0]["id"], json!(alpha_ids[1]));

    // Bounds & permissions validation.
    let over_cap = http
        .get(format!("{base}/events/window?id={mid_id}&before=26"))
        .bearer_auth("token-alice")
        .send()
        .await
        .expect("over cap");
    assert_eq!(over_cap.status(), 400);
    assert_eq!(
        response_json(over_cap).await["code"],
        json!("invalid_cursor")
    );

    let missing_param = http
        .get(format!("{base}/events/window?before=1"))
        .bearer_auth("token-alice")
        .send()
        .await
        .expect("missing id");
    assert_eq!(missing_param.status(), 400);
    assert_eq!(
        response_json(missing_param).await["code"],
        json!("invalid_cursor")
    );

    let write_only = http
        .get(format!("{base}/events/window?id={mid_id}"))
        .bearer_auth("token-writer-only")
        .send()
        .await
        .expect("write only");
    assert_eq!(write_only.status(), 403);
    assert_eq!(response_json(write_only).await["code"], json!("forbidden"));

    // Anti-oracle: absent ID and unauthorized private ID return identical 404 problem body.
    let absent_resp = http
        .get(format!("{base}/events/window?id=event:does-not-exist"))
        .bearer_auth("token-alice")
        .send()
        .await
        .expect("absent");
    assert_eq!(absent_resp.status(), 404);
    let absent_text = absent_resp.text().await.expect("absent text");

    let unauth_resp = http
        .get(format!("{base}/events/window?id={private_carol_id}"))
        .bearer_auth("token-alice")
        .send()
        .await
        .expect("unauth");
    assert_eq!(unauth_resp.status(), 404);
    let unauth_text = unauth_resp.text().await.expect("unauth text");
    assert_eq!(absent_text, unauth_text);
    let absent_json: Value = serde_json::from_str(&absent_text).expect("json");
    assert_eq!(absent_json["code"], json!("event_unavailable"));
    drop(host);

    // Expired event also returns identical 404 event_unavailable.
    let dir_exp = tempdir().expect("temp exp");
    let mut cfg_exp = test_config(dir_exp.path(), Visibility::Addressed, Resources::default());
    cfg_exp.retention_seconds = 1;
    cfg_exp.enforce_expiry = true;
    let host_exp = start_test_host(cfg_exp.clone())
        .await
        .expect("start exp host");
    let base_exp = host_exp
        .discovery
        .trim_end_matches("/.well-known/agentciv")
        .to_owned();
    let exp_receipt = submit_message(
        &http,
        &base_exp,
        "token-alice",
        Outbound {
            sender: "agent:alice",
            recipients: &["agent:bob"],
            id: "msg:expire-soon",
            text: "fleeting",
            topic: Some("tmp"),
        },
    )
    .await;
    let expired_id = exp_receipt["event_id"].as_str().expect("id").to_owned();

    // Wait past retention_seconds and restart once so startup sweep deterministically removes it.
    tokio::time::sleep(Duration::from_millis(2100)).await;
    drop(host_exp);
    let host_exp2 = start_test_host(cfg_exp).await.expect("restart exp host");
    let base_exp2 = host_exp2
        .discovery
        .trim_end_matches("/.well-known/agentciv")
        .to_owned();

    let exp_resp = http
        .get(format!("{base_exp2}/events/window?id={expired_id}"))
        .bearer_auth("token-alice")
        .send()
        .await
        .expect("expired window");
    assert_eq!(exp_resp.status(), 404);
    let exp_text = exp_resp.text().await.expect("expired text");
    assert_eq!(exp_text, absent_text);
}
