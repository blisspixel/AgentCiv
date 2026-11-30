//! Concurrent churn, single-use KeyPackage race, opaque self-removal/exit,
//! 24-hour TTL cascade, restart durability, and adversarial boundary tests
//! for `mls-relay/0.1-draft` (Stage E2d, Refs #209).

use std::net::SocketAddr;
use std::path::Path;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Barrier, mpsc};
use std::thread;

use agentciv_host::merkle;
use agentciv_host::mls_relay::{
    DEFAULT_RETENTION_SECONDS, MAX_OPAQUE_BLOB_BYTES, MlsRelayStore, RelayConfig, RelayError,
    WelcomeSubmission, ciphertext_leaf_hash,
};
use agentciv_host::mls_relay_http::{
    self, MAX_COMMIT_BODY_BYTES, MAX_JSON_BODY_BYTES, MlsRelayState,
};
use reqwest::StatusCode;
use reqwest::blocking::{Client, Response};
use rusqlite::{Connection, params};
use serde_json::{Value, json};
use tokio::net::TcpListener;
use tokio::sync::oneshot;

const PQ_SUITE: &str = "MLS_256_X25519MLKEM768_CHACHA20POLY1305_SHA512_MLDSA65";
const T0: i64 = 1_764_400_000;
const RACE_WORKERS: usize = 8;

struct TestRelayServer {
    base_url: String,
    clock: Arc<AtomicI64>,
    shutdown: Option<oneshot::Sender<()>>,
    handle: Option<thread::JoinHandle<()>>,
}

impl TestRelayServer {
    fn start_in_memory(config: RelayConfig) -> Self {
        let store = MlsRelayStore::open_in_memory(config).expect("open in-memory relay store");
        Self::start_with_store(store, T0)
    }

    fn start_with_db(db_path: &Path, config: RelayConfig, initial_time: i64) -> Self {
        let store = MlsRelayStore::open(db_path, config).expect("open file-backed relay store");
        Self::start_with_store(store, initial_time)
    }

    fn start_with_store(store: MlsRelayStore, initial_time: i64) -> Self {
        let clock = Arc::new(AtomicI64::new(initial_time));
        let clock_for_state = Arc::clone(&clock);
        let state =
            MlsRelayState::with_clock(store, move || clock_for_state.load(Ordering::SeqCst));
        let app = mls_relay_http::router(state);

        let (addr_tx, addr_rx) = mpsc::channel::<SocketAddr>();
        let (shutdown_tx, shutdown_rx) = oneshot::channel::<()>();

        let handle = thread::spawn(move || {
            let rt = tokio::runtime::Builder::new_multi_thread()
                .worker_threads(4)
                .enable_all()
                .build()
                .expect("build tokio runtime");
            rt.block_on(async move {
                let listener = TcpListener::bind("127.0.0.1:0")
                    .await
                    .expect("bind loopback listener");
                let addr = listener.local_addr().expect("local_addr");
                addr_tx.send(addr).expect("send bound address");
                axum::serve(listener, app)
                    .with_graceful_shutdown(async move {
                        let _ = shutdown_rx.await;
                    })
                    .await
                    .expect("serve mls relay router");
            });
        });

        let addr = addr_rx.recv().expect("receive bound address");
        Self {
            base_url: format!("http://{addr}"),
            clock,
            shutdown: Some(shutdown_tx),
            handle: Some(handle),
        }
    }

    fn url(&self, path: &str) -> String {
        format!("{}{path}", self.base_url)
    }

    fn advance_seconds(&self, delta: i64) {
        self.clock.fetch_add(delta, Ordering::SeqCst);
    }

    fn now(&self) -> i64 {
        self.clock.load(Ordering::SeqCst)
    }
}

impl Drop for TestRelayServer {
    fn drop(&mut self) {
        if let Some(tx) = self.shutdown.take() {
            let _ = tx.send(());
        }
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

fn enabled_config() -> RelayConfig {
    RelayConfig {
        writes_enabled: true,
        retention_seconds: DEFAULT_RETENTION_SECONDS,
    }
}

fn client() -> Client {
    Client::builder().build().expect("build reqwest client")
}

fn b64(bytes: &[u8]) -> String {
    merkle::encode_base64(bytes)
}

fn json_body(resp: Response) -> Value {
    serde_json::from_str(&resp.text().expect("read response body")).expect("valid JSON body")
}

fn assert_problem(resp: Response, expected_status: StatusCode, expected_code: &str) -> Value {
    assert_eq!(resp.status(), expected_status);
    let content_type = resp
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    assert!(
        content_type.starts_with("application/problem+json"),
        "expected application/problem+json, got {content_type}"
    );
    let body = json_body(resp);
    assert_eq!(body["status"], expected_status.as_u16());
    assert_eq!(body["code"], expected_code);
    body
}

fn post_json(http: &Client, url: &str, payload: &Value) -> Response {
    http.post(url)
        .header("content-type", "application/json")
        .body(payload.to_string())
        .send()
        .expect("POST json request")
}

fn verify_consistency(old_size: u64, new_size: u64, old_root_hex: &str, cp: &Value) {
    assert_eq!(cp["tree_size"], new_size);
    assert_eq!(cp["consistency_from_size"], old_size);
    let old_root = merkle::decode_hex(old_root_hex).expect("decode old root hex");
    let new_root_hex = cp["root_hash_hex"].as_str().expect("new root_hash_hex");
    let new_root = merkle::decode_hex(new_root_hex).expect("decode new root hex");
    let proof_hashes: Vec<[u8; 32]> = cp["consistency_proof_hex"]
        .as_array()
        .expect("consistency_proof_hex array")
        .iter()
        .map(|entry| merkle::decode_hex(entry.as_str().expect("hex string")).expect("valid hex"))
        .collect();
    assert!(
        merkle::verify_consistency_proof(old_size, new_size, &old_root, &new_root, &proof_hashes),
        "Merkle consistency proof failed from {old_size} to {new_size}"
    );
}

#[test]
fn concurrent_http_epoch_conflict_race_allows_strictly_one_commit() {
    let dir = tempfile::tempdir().expect("tempdir");
    let db_path = dir.path().join("epoch_race.sqlite");
    let server = TestRelayServer::start_with_db(&db_path, enabled_config(), T0);
    let http = client();

    let create_resp = post_json(
        &http,
        &server.url("/mls/v1/groups"),
        &json!({
            "group_id": "grp:race-commit",
            "ciphersuite": PQ_SUITE
        }),
    );
    assert_eq!(create_resp.status(), StatusCode::CREATED);

    // Run two consecutive 8-way concurrent commit races (epoch 0 -> 1, then epoch 1 -> 2).
    let mut prev_root_hex: Option<String> = None;

    for expected_epoch in 0u64..2u64 {
        let barrier = Arc::new(Barrier::new(RACE_WORKERS));
        let mut handles = Vec::with_capacity(RACE_WORKERS);

        for worker_id in 0..RACE_WORKERS {
            let url = server.url("/mls/v1/groups/grp:race-commit/commits");
            let barrier = Arc::clone(&barrier);
            handles.push(thread::spawn(move || {
                let worker_http = client();
                let payload = json!({
                    "expected_epoch": expected_epoch,
                    "commit_blob_b64": b64(format!("commit-e{expected_epoch}-w{worker_id}").as_bytes()),
                    "welcomes": [
                        {
                            "recipient_id": format!("joiner-e{expected_epoch}-w{worker_id}#01"),
                            "blob_b64": b64(format!("welcome-e{expected_epoch}-w{worker_id}").as_bytes())
                        }
                    ]
                });
                barrier.wait();
                let resp = post_json(&worker_http, &url, &payload);
                let status = resp.status();
                let body = json_body(resp);
                (worker_id, status, body)
            }));
        }

        let mut winners = Vec::new();
        let mut conflicts = Vec::new();

        for handle in handles {
            let (worker_id, status, body) = handle.join().expect("race worker panicked");
            if status == StatusCode::CREATED {
                assert_eq!(body["previous_epoch"], expected_epoch);
                assert_eq!(body["new_epoch"], expected_epoch + 1);
                winners.push((worker_id, body));
            } else {
                assert_eq!(
                    status,
                    StatusCode::CONFLICT,
                    "losing worker {worker_id} returned unexpected status {status}: {body}"
                );
                assert_eq!(body["code"], "epoch_conflict");
                assert_eq!(body["current_epoch"], expected_epoch + 1);
                conflicts.push(worker_id);
            }
        }

        assert_eq!(
            winners.len(),
            1,
            "strictly one commit must win epoch {expected_epoch}"
        );
        assert_eq!(
            conflicts.len(),
            RACE_WORKERS - 1,
            "all remaining workers must receive 409 epoch_conflict"
        );

        let (winner_id, winner_body) = &winners[0];
        let new_epoch = expected_epoch + 1;

        // Group epoch must have advanced by strictly 1.
        let group = json_body(
            http.get(server.url("/mls/v1/groups/grp:race-commit"))
                .send()
                .expect("GET group"),
        );
        assert_eq!(group["current_epoch"], new_epoch);

        // Merkle checkpoint leaf count must have advanced by strictly 1.
        let cp_url = match expected_epoch {
            0 => server.url("/mls/v1/groups/grp:race-commit/checkpoint"),
            old => server.url(&format!(
                "/mls/v1/groups/grp:race-commit/checkpoint?old_size={old}"
            )),
        };
        let cp = json_body(http.get(cp_url).send().expect("GET checkpoint"));
        assert_eq!(cp["tree_size"], new_epoch);
        if let Some(ref old_root) = prev_root_hex {
            verify_consistency(expected_epoch, new_epoch, old_root, &cp);
        }
        prev_root_hex = Some(
            cp["root_hash_hex"]
                .as_str()
                .expect("root_hash_hex")
                .to_owned(),
        );

        // Envelopes list must contain strictly one new commit matching the winner.
        let envs = json_body(
            http.get(server.url("/mls/v1/groups/grp:race-commit/envelopes"))
                .send()
                .expect("GET envelopes"),
        );
        let env_list = envs["envelopes"].as_array().expect("envelopes array");
        assert_eq!(env_list.len() as u64, new_epoch);
        let last_env = env_list.last().expect("latest envelope");
        assert_eq!(last_env["seq"], winner_body["commit_seq"]);
        assert_eq!(last_env["blob_sha256"], winner_body["commit_sha256"]);

        // Zero partial envelopes: only the winner's Welcome exists; all losers have 0 welcomes.
        for worker_id in 0..RACE_WORKERS {
            let recipient = format!("joiner-e{expected_epoch}-w{worker_id}#01");
            let encoded_recipient = recipient.replace('#', "%23");
            let welcomes = json_body(
                http.get(server.url(&format!("/mls/v1/welcomes/{encoded_recipient}")))
                    .send()
                    .expect("GET welcomes"),
            );
            let list = welcomes["welcomes"].as_array().expect("welcomes array");
            if worker_id == *winner_id {
                assert_eq!(list.len(), 1, "winner welcome must be stored");
                assert_eq!(list[0]["epoch"], new_epoch);
            } else {
                assert!(
                    list.is_empty(),
                    "losing worker {worker_id} must have zero partial welcomes"
                );
            }
        }
    }
}

#[test]
fn concurrent_http_single_use_key_package_claim_race() {
    let dir = tempfile::tempdir().expect("tempdir");
    let db_path = dir.path().join("kp_race.sqlite");
    let server = TestRelayServer::start_with_db(&db_path, enabled_config(), T0);
    let http = client();

    let kp_bytes = b"single-use-pq-keypackage-bob";
    let kp_b64 = b64(kp_bytes);
    let expected_sha256 = merkle::encode_hex(&merkle::sha256_bytes(kp_bytes));

    let publish_resp = post_json(
        &http,
        &server.url("/mls/v1/key-packages"),
        &json!({
            "kp_id": "kp:race-single",
            "principal_id": "bob#race",
            "ciphersuite": PQ_SUITE,
            "blob_b64": kp_b64
        }),
    );
    assert_eq!(publish_resp.status(), StatusCode::CREATED);

    let barrier = Arc::new(Barrier::new(RACE_WORKERS));
    let mut handles = Vec::with_capacity(RACE_WORKERS);

    for _ in 0..RACE_WORKERS {
        let url = server.url("/mls/v1/key-packages/consume");
        let barrier = Arc::clone(&barrier);
        handles.push(thread::spawn(move || {
            let worker_http = client();
            let payload = json!({ "principal_id": "bob#race" });
            barrier.wait();
            let resp = post_json(&worker_http, &url, &payload);
            let status = resp.status();
            let body = json_body(resp);
            (status, body)
        }));
    }

    let mut wins = 0usize;
    let mut not_founds = 0usize;
    for handle in handles {
        let (status, body) = handle.join().expect("kp race worker panicked");
        if status == StatusCode::OK {
            assert_eq!(body["kp_id"], "kp:race-single");
            assert_eq!(body["principal_id"], "bob#race");
            assert_eq!(body["blob_b64"], kp_b64);
            assert_eq!(body["blob_sha256"], expected_sha256);
            assert_eq!(body["consumed"], true);
            wins += 1;
        } else {
            assert_eq!(status, StatusCode::NOT_FOUND);
            assert_eq!(body["code"], "not_found");
            not_founds += 1;
        }
    }

    assert_eq!(wins, 1, "strictly one claim must receive the KeyPackage");
    assert_eq!(
        not_founds,
        RACE_WORKERS - 1,
        "all remaining claims must receive 404"
    );

    // Subsequent sequential claim must also return 404.
    let follow_up = post_json(
        &http,
        &server.url("/mls/v1/key-packages/consume"),
        &json!({ "principal_id": "bob#race" }),
    );
    assert_problem(follow_up, StatusCode::NOT_FOUND, "not_found");

    // Verify atomic hard-delete directly in SQLite.
    drop(server);
    let conn = Connection::open(&db_path).expect("open sqlite for inspection");
    let remaining_kps: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM mls_key_packages WHERE principal_id = 'bob#race'",
            [],
            |row| row.get(0),
        )
        .expect("count key packages");
    assert_eq!(remaining_kps, 0);
}

#[test]
fn multi_epoch_churn_opaque_self_removal_key_rotation_and_merkle_consistency() {
    let server = TestRelayServer::start_in_memory(enabled_config());
    let http = client();

    // Publish initial KeyPackages for bob, carol, and dave.
    for (kp_id, principal, raw) in [
        ("kp:bob-1", "bob#02", b"kp-bob-initial".as_slice()),
        ("kp:carol-1", "carol#03", b"kp-carol-initial".as_slice()),
        ("kp:dave-1", "dave#04", b"kp-dave-initial".as_slice()),
    ] {
        let resp = post_json(
            &http,
            &server.url("/mls/v1/key-packages"),
            &json!({
                "kp_id": kp_id,
                "principal_id": principal,
                "ciphersuite": PQ_SUITE,
                "blob_b64": b64(raw)
            }),
        );
        assert_eq!(resp.status(), StatusCode::CREATED);
    }

    // Create group at epoch 0.
    let created = post_json(
        &http,
        &server.url("/mls/v1/groups"),
        &json!({
            "group_id": "grp:churn-room",
            "ciphersuite": PQ_SUITE
        }),
    );
    assert_eq!(created.status(), StatusCode::CREATED);

    let mut checkpoints: Vec<(u64, String)> = Vec::new();
    let mut record_checkpoint = |expected_epoch: u64| {
        let group = json_body(
            http.get(server.url("/mls/v1/groups/grp:churn-room"))
                .send()
                .expect("GET group"),
        );
        assert_eq!(group["current_epoch"], expected_epoch);

        let url = match checkpoints.last() {
            None => server.url("/mls/v1/groups/grp:churn-room/checkpoint"),
            Some((prev_size, _)) => server.url(&format!(
                "/mls/v1/groups/grp:churn-room/checkpoint?old_size={prev_size}"
            )),
        };
        let cp = json_body(http.get(url).send().expect("GET checkpoint"));
        let new_size = cp["tree_size"].as_u64().expect("tree_size");
        let new_root = cp["root_hash_hex"]
            .as_str()
            .expect("root_hash_hex")
            .to_owned();
        if let Some((prev_size, prev_root)) = checkpoints.last() {
            verify_consistency(*prev_size, new_size, prev_root, &cp);
        }
        checkpoints.push((new_size, new_root));
    };

    // Epoch 0 -> 1: Claim bob's KP, add bob with Welcome, send 2 opaque app messages.
    let bob_kp = json_body(post_json(
        &http,
        &server.url("/mls/v1/key-packages/consume"),
        &json!({ "principal_id": "bob#02" }),
    ));
    assert_eq!(bob_kp["kp_id"], "kp:bob-1");
    let c1 = post_json(
        &http,
        &server.url("/mls/v1/groups/grp:churn-room/commits"),
        &json!({
            "expected_epoch": 0,
            "commit_blob_b64": b64(b"opaque-commit-add-bob"),
            "welcomes": [{ "recipient_id": "bob#02", "blob_b64": b64(b"opaque-welcome-bob") }]
        }),
    );
    assert_eq!(c1.status(), StatusCode::CREATED);
    for msg in [b"e1-msg-a".as_slice(), b"e1-msg-b".as_slice()] {
        let r = post_json(
            &http,
            &server.url("/mls/v1/groups/grp:churn-room/messages"),
            &json!({ "epoch": 1, "blob_b64": b64(msg) }),
        );
        assert_eq!(r.status(), StatusCode::CREATED);
    }
    record_checkpoint(1);

    // Epoch 1 -> 2: Claim carol's KP, add carol with Welcome, send 2 opaque app messages.
    let carol_kp = json_body(post_json(
        &http,
        &server.url("/mls/v1/key-packages/consume"),
        &json!({ "principal_id": "carol#03" }),
    ));
    assert_eq!(carol_kp["kp_id"], "kp:carol-1");
    let c2 = post_json(
        &http,
        &server.url("/mls/v1/groups/grp:churn-room/commits"),
        &json!({
            "expected_epoch": 1,
            "commit_blob_b64": b64(b"opaque-commit-add-carol"),
            "welcomes": [{ "recipient_id": "carol#03", "blob_b64": b64(b"opaque-welcome-carol") }]
        }),
    );
    assert_eq!(c2.status(), StatusCode::CREATED);
    for msg in [b"e2-msg-a".as_slice(), b"e2-msg-b".as_slice()] {
        let r = post_json(
            &http,
            &server.url("/mls/v1/groups/grp:churn-room/messages"),
            &json!({ "epoch": 2, "blob_b64": b64(msg) }),
        );
        assert_eq!(r.status(), StatusCode::CREATED);
    }
    record_checkpoint(2);

    // Epoch 2 -> 3: KeyPackage rotation for bob (FIFO consumption) + opaque rekey commit.
    for (kp_id, raw) in [
        ("kp:bob-rot-1", b"kp-bob-rotated-1".as_slice()),
        ("kp:bob-rot-2", b"kp-bob-rotated-2".as_slice()),
    ] {
        let r = post_json(
            &http,
            &server.url("/mls/v1/key-packages"),
            &json!({
                "kp_id": kp_id,
                "principal_id": "bob#02",
                "ciphersuite": PQ_SUITE,
                "blob_b64": b64(raw)
            }),
        );
        assert_eq!(r.status(), StatusCode::CREATED);
        server.advance_seconds(1);
    }
    let rot_claimed = json_body(post_json(
        &http,
        &server.url("/mls/v1/key-packages/consume"),
        &json!({ "principal_id": "bob#02" }),
    ));
    assert_eq!(rot_claimed["kp_id"], "kp:bob-rot-1");
    let c3 = post_json(
        &http,
        &server.url("/mls/v1/groups/grp:churn-room/commits"),
        &json!({
            "expected_epoch": 2,
            "commit_blob_b64": b64(b"opaque-commit-rekey-bob"),
            "welcomes": []
        }),
    );
    assert_eq!(c3.status(), StatusCode::CREATED);
    let m3 = post_json(
        &http,
        &server.url("/mls/v1/groups/grp:churn-room/messages"),
        &json!({ "epoch": 3, "blob_b64": b64(b"e3-msg-after-rekey") }),
    );
    assert_eq!(m3.status(), StatusCode::CREATED);
    record_checkpoint(3);

    // Epoch 3 -> 4: Opaque self-removal / voluntary exit commit (relay sees only ciphertext).
    let c4 = post_json(
        &http,
        &server.url("/mls/v1/groups/grp:churn-room/commits"),
        &json!({
            "expected_epoch": 3,
            "commit_blob_b64": b64(b"opaque-self-remove-carol-exit"),
            "welcomes": []
        }),
    );
    assert_eq!(c4.status(), StatusCode::CREATED);
    // Stale message encrypted under pre-exit epoch 3 is rejected with 409 epoch_conflict.
    let stale = post_json(
        &http,
        &server.url("/mls/v1/groups/grp:churn-room/messages"),
        &json!({ "epoch": 3, "blob_b64": b64(b"stale-pre-exit-ciphertext") }),
    );
    let stale_body = assert_problem(stale, StatusCode::CONFLICT, "epoch_conflict");
    assert_eq!(stale_body["current_epoch"], 4);
    for msg in [
        b"e4-post-exit-msg-1".as_slice(),
        b"e4-post-exit-msg-2".as_slice(),
    ] {
        let r = post_json(
            &http,
            &server.url("/mls/v1/groups/grp:churn-room/messages"),
            &json!({ "epoch": 4, "blob_b64": b64(msg) }),
        );
        assert_eq!(r.status(), StatusCode::CREATED);
    }
    record_checkpoint(4);

    // Epoch 4 -> 5: Claim dave's KP, add dave with Welcome, send 1 app message.
    let dave_kp = json_body(post_json(
        &http,
        &server.url("/mls/v1/key-packages/consume"),
        &json!({ "principal_id": "dave#04" }),
    ));
    assert_eq!(dave_kp["kp_id"], "kp:dave-1");
    let c5 = post_json(
        &http,
        &server.url("/mls/v1/groups/grp:churn-room/commits"),
        &json!({
            "expected_epoch": 4,
            "commit_blob_b64": b64(b"opaque-commit-add-dave"),
            "welcomes": [{ "recipient_id": "dave#04", "blob_b64": b64(b"opaque-welcome-dave") }]
        }),
    );
    assert_eq!(c5.status(), StatusCode::CREATED);
    let m5 = post_json(
        &http,
        &server.url("/mls/v1/groups/grp:churn-room/messages"),
        &json!({ "epoch": 5, "blob_b64": b64(b"e5-msg-with-dave") }),
    );
    assert_eq!(m5.status(), StatusCode::CREATED);
    record_checkpoint(5);

    // Epoch 5 -> 6: Opaque self-removal of dave + final app message.
    let c6 = post_json(
        &http,
        &server.url("/mls/v1/groups/grp:churn-room/commits"),
        &json!({
            "expected_epoch": 5,
            "commit_blob_b64": b64(b"opaque-self-remove-dave-exit"),
            "welcomes": []
        }),
    );
    assert_eq!(c6.status(), StatusCode::CREATED);
    let m6 = post_json(
        &http,
        &server.url("/mls/v1/groups/grp:churn-room/messages"),
        &json!({ "epoch": 6, "blob_b64": b64(b"e6-final-msg") }),
    );
    assert_eq!(m6.status(), StatusCode::CREATED);
    record_checkpoint(6);

    // Verify full-span consistency proof directly from epoch 1 to epoch 6.
    let (first_size, ref first_root) = checkpoints[0];
    let (final_size, ref final_root) = *checkpoints.last().expect("final checkpoint");
    assert_eq!(final_size, 15); // 6 commits + 9 private messages (welcomes are separate)
    let span_cp = json_body(
        http.get(server.url(&format!(
            "/mls/v1/groups/grp:churn-room/checkpoint?old_size={first_size}"
        )))
        .send()
        .expect("GET span checkpoint"),
    );
    verify_consistency(first_size, final_size, first_root, &span_cp);

    // Independently recompute the Merkle root from paginated envelopes.
    let mut after_seq = 0u64;
    let mut all_envelopes = Vec::new();
    loop {
        let page = json_body(
            http.get(server.url(&format!(
                "/mls/v1/groups/grp:churn-room/envelopes?after_seq={after_seq}&limit=4"
            )))
            .send()
            .expect("GET paginated envelopes"),
        );
        let items = page["envelopes"].as_array().expect("envelopes array");
        if items.is_empty() {
            break;
        }
        all_envelopes.extend(items.iter().cloned());
        after_seq = page["next_after_seq"].as_u64().expect("next_after_seq");
    }
    assert_eq!(all_envelopes.len() as u64, final_size);
    let leaves: Vec<[u8; 32]> = all_envelopes
        .iter()
        .map(|env| {
            let digest = merkle::decode_hex(env["blob_sha256"].as_str().expect("blob_sha256"))
                .expect("valid sha256 hex");
            ciphertext_leaf_hash(&digest)
        })
        .collect();
    assert_eq!(merkle::encode_hex(&merkle::root_hash(&leaves)), *final_root);

    // Verify every Welcome was delivered to its intended recipient only.
    for (encoded_recipient, expected_epoch) in [
        ("bob%2302", 1u64),
        ("carol%2303", 2u64),
        ("dave%2304", 5u64),
    ] {
        let w = json_body(
            http.get(server.url(&format!("/mls/v1/welcomes/{encoded_recipient}")))
                .send()
                .expect("GET welcomes"),
        );
        let list = w["welcomes"].as_array().expect("welcomes array");
        assert_eq!(list.len(), 1);
        assert_eq!(list[0]["epoch"], expected_epoch);
    }
}

#[test]
fn ttl_expiry_and_on_delete_cascade_purge_leaves_zero_orphans() {
    let dir = tempfile::tempdir().expect("tempdir");
    let db_path = dir.path().join("ttl_cascade.sqlite");
    let server = TestRelayServer::start_with_db(&db_path, enabled_config(), T0);
    let http = client();

    // Create expiring group, KeyPackage, commit, welcome, and private message at T0.
    assert_eq!(
        post_json(
            &http,
            &server.url("/mls/v1/key-packages"),
            &json!({
                "kp_id": "kp:expiring-1",
                "principal_id": "alice#ttl",
                "ciphersuite": PQ_SUITE,
                "blob_b64": b64(b"kp-expiring")
            }),
        )
        .status(),
        StatusCode::CREATED
    );
    assert_eq!(
        post_json(
            &http,
            &server.url("/mls/v1/groups"),
            &json!({ "group_id": "grp:expiring", "ciphersuite": PQ_SUITE }),
        )
        .status(),
        StatusCode::CREATED
    );
    assert_eq!(
        post_json(
            &http,
            &server.url("/mls/v1/groups/grp:expiring/commits"),
            &json!({
                "expected_epoch": 0,
                "commit_blob_b64": b64(b"commit-expiring"),
                "welcomes": [{ "recipient_id": "bob#ttl", "blob_b64": b64(b"welcome-expiring") }]
            }),
        )
        .status(),
        StatusCode::CREATED
    );
    assert_eq!(
        post_json(
            &http,
            &server.url("/mls/v1/groups/grp:expiring/messages"),
            &json!({ "epoch": 1, "blob_b64": b64(b"pm-expiring") }),
        )
        .status(),
        StatusCode::CREATED
    );

    // Advance 1 hour and create a surviving group + KeyPackage + commit.
    server.advance_seconds(3_600);
    assert_eq!(
        post_json(
            &http,
            &server.url("/mls/v1/key-packages"),
            &json!({
                "kp_id": "kp:survivor-1",
                "principal_id": "alice#ttl",
                "ciphersuite": PQ_SUITE,
                "blob_b64": b64(b"kp-survivor")
            }),
        )
        .status(),
        StatusCode::CREATED
    );
    assert_eq!(
        post_json(
            &http,
            &server.url("/mls/v1/groups"),
            &json!({ "group_id": "grp:survivor", "ciphersuite": PQ_SUITE }),
        )
        .status(),
        StatusCode::CREATED
    );
    assert_eq!(
        post_json(
            &http,
            &server.url("/mls/v1/groups/grp:survivor/commits"),
            &json!({
                "expected_epoch": 0,
                "commit_blob_b64": b64(b"commit-survivor"),
                "welcomes": []
            }),
        )
        .status(),
        StatusCode::CREATED
    );

    // 1 second before 24-hour TTL: grp:expiring is still live.
    server.advance_seconds(DEFAULT_RETENTION_SECONDS - 3_600 - 1);
    assert_eq!(
        http.get(server.url("/mls/v1/groups/grp:expiring"))
            .send()
            .expect("GET live before TTL")
            .status(),
        StatusCode::OK
    );

    // Exact 24-hour TTL boundary: grp:expiring reads and writes must fail cleanly with 404.
    server.advance_seconds(1);
    assert_eq!(server.now(), T0 + DEFAULT_RETENTION_SECONDS);

    assert_problem(
        http.get(server.url("/mls/v1/groups/grp:expiring"))
            .send()
            .expect("GET expired group"),
        StatusCode::NOT_FOUND,
        "not_found",
    );
    assert_problem(
        http.get(server.url("/mls/v1/groups/grp:expiring/envelopes"))
            .send()
            .expect("GET expired envelopes"),
        StatusCode::NOT_FOUND,
        "not_found",
    );
    assert_problem(
        http.get(server.url("/mls/v1/groups/grp:expiring/checkpoint"))
            .send()
            .expect("GET expired checkpoint"),
        StatusCode::NOT_FOUND,
        "not_found",
    );
    assert_problem(
        post_json(
            &http,
            &server.url("/mls/v1/groups/grp:expiring/commits"),
            &json!({ "expected_epoch": 1, "commit_blob_b64": b64(b"late-commit"), "welcomes": [] }),
        ),
        StatusCode::NOT_FOUND,
        "not_found",
    );
    assert_problem(
        post_json(
            &http,
            &server.url("/mls/v1/groups/grp:expiring/messages"),
            &json!({ "epoch": 1, "blob_b64": b64(b"late-pm") }),
        ),
        StatusCode::NOT_FOUND,
        "not_found",
    );
    let bob_welcomes = json_body(
        http.get(server.url("/mls/v1/welcomes/bob%23ttl"))
            .send()
            .expect("GET expired welcomes"),
    );
    assert!(
        bob_welcomes["welcomes"]
            .as_array()
            .expect("array")
            .is_empty()
    );

    // Prune expired records via HTTP and verify exact counts.
    let prune = json_body(post_json(&http, &server.url("/mls/v1/prune"), &json!({})));
    assert_eq!(prune["groups_deleted"], 1);
    assert_eq!(prune["envelopes_deleted"], 3); // commit + welcome + private_message
    assert_eq!(prune["key_packages_deleted"], 1);

    // Survivor group remains healthy.
    assert_eq!(
        http.get(server.url("/mls/v1/groups/grp:survivor"))
            .send()
            .expect("GET survivor")
            .status(),
        StatusCode::OK
    );

    // Drop server and inspect SQLite tables directly for zero orphans.
    drop(server);
    let conn = Connection::open(&db_path).expect("open sqlite");
    let expired_groups: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM mls_groups WHERE group_id = 'grp:expiring'",
            [],
            |r| r.get(0),
        )
        .expect("count expired groups");
    let expired_envs: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM mls_envelopes WHERE group_id = 'grp:expiring'",
            [],
            |r| r.get(0),
        )
        .expect("count expired envs");
    let expired_kps: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM mls_key_packages WHERE kp_id = 'kp:expiring-1'",
            [],
            |r| r.get(0),
        )
        .expect("count expired kps");
    assert_eq!(expired_groups, 0);
    assert_eq!(expired_envs, 0);
    assert_eq!(expired_kps, 0);

    // Verify ON DELETE CASCADE directly even if an envelope's expires_at is pushed past the group's.
    let cascade_db = dir.path().join("explicit_cascade.sqlite");
    {
        let mut store = MlsRelayStore::open(&cascade_db, enabled_config()).expect("open cascade");
        store
            .create_group("grp:skew", PQ_SUITE, T0)
            .expect("create skew group");
        store
            .submit_commit(
                "grp:skew",
                0,
                &b64(b"skew-commit"),
                &[WelcomeSubmission {
                    recipient_id: "bob#skew".to_owned(),
                    blob_b64: b64(b"skew-welcome"),
                }],
                T0 + 10,
            )
            .expect("submit skew commit");
        store
            .submit_private_message("grp:skew", 1, &b64(b"skew-pm"), T0 + 20)
            .expect("submit skew pm");
    }
    // Artificially extend envelope expires_at beyond the group's expires_at.
    {
        let raw = Connection::open(&cascade_db).expect("open raw");
        raw.execute(
            "UPDATE mls_envelopes SET expires_at = ?1 WHERE group_id = 'grp:skew'",
            params![T0 + DEFAULT_RETENTION_SECONDS + 9_999],
        )
        .expect("extend envelope expires_at");
    }
    // Reopen through MlsRelayStore (enforces PRAGMA foreign_keys=ON) and prune at group expiry.
    {
        let mut store = MlsRelayStore::open(&cascade_db, enabled_config()).expect("reopen cascade");
        let report = store
            .prune_expired(T0 + DEFAULT_RETENTION_SECONDS)
            .expect("prune skew group");
        assert_eq!(report.groups_deleted, 1);
    }
    let raw = Connection::open(&cascade_db).expect("open raw check");
    let orphan_envelopes: i64 = raw
        .query_row("SELECT COUNT(*) FROM mls_envelopes", [], |r| r.get(0))
        .expect("count orphan envelopes");
    assert_eq!(
        orphan_envelopes, 0,
        "ON DELETE CASCADE must remove all child envelopes when parent group is deleted"
    );
}

#[test]
fn restart_durability_mid_churn_preserves_state_and_deleted_key_packages() {
    let dir = tempfile::tempdir().expect("tempdir");
    let db_path = dir.path().join("restart_durability.sqlite");
    let http = client();

    // Phase 1: Populate state, consume one of two KeyPackages, advance 2 epochs, then shut down.
    let (cp_before_size, cp_before_root, envs_before) = {
        let server = TestRelayServer::start_with_db(&db_path, enabled_config(), T0);

        for (kp_id, raw) in [
            ("kp:dur-1", b"dur-kp-1".as_slice()),
            ("kp:dur-2", b"dur-kp-2".as_slice()),
        ] {
            assert_eq!(
                post_json(
                    &http,
                    &server.url("/mls/v1/key-packages"),
                    &json!({
                        "kp_id": kp_id,
                        "principal_id": "bob#dur",
                        "ciphersuite": PQ_SUITE,
                        "blob_b64": b64(raw)
                    }),
                )
                .status(),
                StatusCode::CREATED
            );
            server.advance_seconds(1);
        }

        // Consume kp:dur-1 before restart.
        let consumed = json_body(post_json(
            &http,
            &server.url("/mls/v1/key-packages/consume"),
            &json!({ "principal_id": "bob#dur" }),
        ));
        assert_eq!(consumed["kp_id"], "kp:dur-1");

        assert_eq!(
            post_json(
                &http,
                &server.url("/mls/v1/groups"),
                &json!({ "group_id": "grp:durable", "ciphersuite": PQ_SUITE }),
            )
            .status(),
            StatusCode::CREATED
        );
        assert_eq!(
            post_json(
                &http,
                &server.url("/mls/v1/groups/grp:durable/commits"),
                &json!({
                    "expected_epoch": 0,
                    "commit_blob_b64": b64(b"dur-commit-1"),
                    "welcomes": [{ "recipient_id": "bob#dur", "blob_b64": b64(b"dur-welcome-1") }]
                }),
            )
            .status(),
            StatusCode::CREATED
        );
        assert_eq!(
            post_json(
                &http,
                &server.url("/mls/v1/groups/grp:durable/messages"),
                &json!({ "epoch": 1, "blob_b64": b64(b"dur-pm-1") }),
            )
            .status(),
            StatusCode::CREATED
        );
        assert_eq!(
            post_json(
                &http,
                &server.url("/mls/v1/groups/grp:durable/commits"),
                &json!({
                    "expected_epoch": 1,
                    "commit_blob_b64": b64(b"dur-commit-2"),
                    "welcomes": []
                }),
            )
            .status(),
            StatusCode::CREATED
        );

        let cp = json_body(
            http.get(server.url("/mls/v1/groups/grp:durable/checkpoint"))
                .send()
                .expect("GET checkpoint before restart"),
        );
        let envs = json_body(
            http.get(server.url("/mls/v1/groups/grp:durable/envelopes"))
                .send()
                .expect("GET envelopes before restart"),
        );
        (
            cp["tree_size"].as_u64().expect("tree_size"),
            cp["root_hash_hex"].as_str().expect("root_hash").to_owned(),
            envs["envelopes"].clone(),
        )
    };

    // Phase 2: Reopen same SQLite file and verify all durable state + deleted KeyPackage.
    let server = TestRelayServer::start_with_db(&db_path, enabled_config(), T0 + 100);

    let group = json_body(
        http.get(server.url("/mls/v1/groups/grp:durable"))
            .send()
            .expect("GET group after restart"),
    );
    assert_eq!(group["current_epoch"], 2);

    let envs_after = json_body(
        http.get(server.url("/mls/v1/groups/grp:durable/envelopes"))
            .send()
            .expect("GET envelopes after restart"),
    );
    assert_eq!(envs_after["envelopes"], envs_before);

    let cp_after = json_body(
        http.get(server.url("/mls/v1/groups/grp:durable/checkpoint"))
            .send()
            .expect("GET checkpoint after restart"),
    );
    assert_eq!(cp_after["tree_size"], cp_before_size);
    assert_eq!(cp_after["root_hash_hex"], cp_before_root);

    // Remaining KeyPackage kp:dur-2 survives; previously claimed kp:dur-1 stays deleted.
    let second_claim = json_body(post_json(
        &http,
        &server.url("/mls/v1/key-packages/consume"),
        &json!({ "principal_id": "bob#dur" }),
    ));
    assert_eq!(second_claim["kp_id"], "kp:dur-2");
    assert_problem(
        post_json(
            &http,
            &server.url("/mls/v1/key-packages/consume"),
            &json!({ "principal_id": "bob#dur" }),
        ),
        StatusCode::NOT_FOUND,
        "not_found",
    );

    // Continue churn after restart (epoch 2 -> 3) and verify Merkle consistency across restart.
    assert_eq!(
        post_json(
            &http,
            &server.url("/mls/v1/groups/grp:durable/commits"),
            &json!({
                "expected_epoch": 2,
                "commit_blob_b64": b64(b"dur-commit-3-after-restart"),
                "welcomes": []
            }),
        )
        .status(),
        StatusCode::CREATED
    );
    let cp_post_churn = json_body(
        http.get(server.url(&format!(
            "/mls/v1/groups/grp:durable/checkpoint?old_size={cp_before_size}"
        )))
        .send()
        .expect("GET post-restart checkpoint"),
    );
    verify_consistency(
        cp_before_size,
        cp_before_size + 1,
        &cp_before_root,
        &cp_post_churn,
    );
}

#[test]
fn adversarial_boundaries_oversized_duplicates_epoch_jumps_and_writes_disabled() {
    let dir = tempfile::tempdir().expect("tempdir");
    let db_path = dir.path().join("adversarial.sqlite");
    let http = client();

    {
        let server = TestRelayServer::start_with_db(&db_path, enabled_config(), T0);

        // Setup a group and KeyPackage.
        assert_eq!(
            post_json(
                &http,
                &server.url("/mls/v1/groups"),
                &json!({ "group_id": "grp:adv-bounds", "ciphersuite": PQ_SUITE }),
            )
            .status(),
            StatusCode::CREATED
        );
        assert_eq!(
            post_json(
                &http,
                &server.url("/mls/v1/key-packages"),
                &json!({
                    "kp_id": "kp:adv-1",
                    "principal_id": "alice#adv",
                    "ciphersuite": PQ_SUITE,
                    "blob_b64": b64(b"valid-kp")
                }),
            )
            .status(),
            StatusCode::CREATED
        );

        // 1. Duplicate group_id and kp_id -> 409 conflict.
        assert_problem(
            post_json(
                &http,
                &server.url("/mls/v1/groups"),
                &json!({ "group_id": "grp:adv-bounds", "ciphersuite": PQ_SUITE }),
            ),
            StatusCode::CONFLICT,
            "conflict",
        );
        assert_problem(
            post_json(
                &http,
                &server.url("/mls/v1/key-packages"),
                &json!({
                    "kp_id": "kp:adv-1",
                    "principal_id": "alice#adv",
                    "ciphersuite": PQ_SUITE,
                    "blob_b64": b64(b"dup-kp")
                }),
            ),
            StatusCode::CONFLICT,
            "conflict",
        );

        // 2. Oversized decoded opaque blobs (MAX_OPAQUE_BLOB_BYTES + 1) -> 413 payload_too_large.
        let oversized_b64 = b64(&vec![0x55u8; MAX_OPAQUE_BLOB_BYTES + 1]);
        assert_problem(
            post_json(
                &http,
                &server.url("/mls/v1/key-packages"),
                &json!({
                    "kp_id": "kp:too-big",
                    "principal_id": "alice#adv",
                    "ciphersuite": PQ_SUITE,
                    "blob_b64": oversized_b64
                }),
            ),
            StatusCode::PAYLOAD_TOO_LARGE,
            "payload_too_large",
        );
        assert_problem(
            post_json(
                &http,
                &server.url("/mls/v1/groups/grp:adv-bounds/commits"),
                &json!({
                    "expected_epoch": 0,
                    "commit_blob_b64": oversized_b64,
                    "welcomes": []
                }),
            ),
            StatusCode::PAYLOAD_TOO_LARGE,
            "payload_too_large",
        );
        assert_problem(
            post_json(
                &http,
                &server.url("/mls/v1/groups/grp:adv-bounds/messages"),
                &json!({ "epoch": 0, "blob_b64": oversized_b64 }),
            ),
            StatusCode::PAYLOAD_TOO_LARGE,
            "payload_too_large",
        );

        // 3. Oversized HTTP JSON bodies exceeding route limits -> 413 payload_too_large.
        let over_json_limit = "a".repeat(MAX_JSON_BODY_BYTES + 64);
        assert_problem(
            http.post(server.url("/mls/v1/groups/grp:adv-bounds/messages"))
                .header("content-type", "application/json")
                .body(over_json_limit)
                .send()
                .expect("oversized message body"),
            StatusCode::PAYLOAD_TOO_LARGE,
            "payload_too_large",
        );
        let over_commit_limit = "a".repeat(MAX_COMMIT_BODY_BYTES + 64);
        assert_problem(
            http.post(server.url("/mls/v1/groups/grp:adv-bounds/commits"))
                .header("content-type", "application/json")
                .body(over_commit_limit)
                .send()
                .expect("oversized commit body"),
            StatusCode::PAYLOAD_TOO_LARGE,
            "payload_too_large",
        );

        // 4. Invalid epoch jumps (future, u64::MAX, stale) -> 409 epoch_conflict with zero writes.
        for bad_epoch in [1u64, 2u64, u64::MAX] {
            let body = assert_problem(
                post_json(
                    &http,
                    &server.url("/mls/v1/groups/grp:adv-bounds/commits"),
                    &json!({
                        "expected_epoch": bad_epoch,
                        "commit_blob_b64": b64(b"bad-jump"),
                        "welcomes": []
                    }),
                ),
                StatusCode::CONFLICT,
                "epoch_conflict",
            );
            assert_eq!(body["current_epoch"], 0);
        }
        // Advance cleanly 0 -> 1, then verify stale epoch 0 and future epoch 5 both fail.
        assert_eq!(
            post_json(
                &http,
                &server.url("/mls/v1/groups/grp:adv-bounds/commits"),
                &json!({
                    "expected_epoch": 0,
                    "commit_blob_b64": b64(b"valid-commit-0-to-1"),
                    "welcomes": []
                }),
            )
            .status(),
            StatusCode::CREATED
        );
        for bad_msg_epoch in [0u64, 5u64] {
            let body = assert_problem(
                post_json(
                    &http,
                    &server.url("/mls/v1/groups/grp:adv-bounds/messages"),
                    &json!({ "epoch": bad_msg_epoch, "blob_b64": b64(b"bad-epoch-pm") }),
                ),
                StatusCode::CONFLICT,
                "epoch_conflict",
            );
            assert_eq!(body["current_epoch"], 1);
        }
        let envs = json_body(
            http.get(server.url("/mls/v1/groups/grp:adv-bounds/envelopes"))
                .send()
                .expect("GET envelopes"),
        );
        assert_eq!(envs["envelopes"].as_array().expect("array").len(), 1);
    }

    // 5. Reopen same DB with writes_enabled: false -> all writes fail closed (503), reads still work.
    let readonly_server = TestRelayServer::start_with_db(
        &db_path,
        RelayConfig {
            writes_enabled: false,
            retention_seconds: DEFAULT_RETENTION_SECONDS,
        },
        T0 + 50,
    );

    assert_problem(
        post_json(
            &http,
            &readonly_server.url("/mls/v1/key-packages"),
            &json!({
                "kp_id": "kp:blocked",
                "principal_id": "alice#adv",
                "ciphersuite": PQ_SUITE,
                "blob_b64": b64(b"blocked")
            }),
        ),
        StatusCode::SERVICE_UNAVAILABLE,
        "writes_disabled",
    );
    assert_problem(
        post_json(
            &http,
            &readonly_server.url("/mls/v1/key-packages/consume"),
            &json!({ "principal_id": "alice#adv" }),
        ),
        StatusCode::SERVICE_UNAVAILABLE,
        "writes_disabled",
    );
    assert_problem(
        post_json(
            &http,
            &readonly_server.url("/mls/v1/groups"),
            &json!({ "group_id": "grp:blocked", "ciphersuite": PQ_SUITE }),
        ),
        StatusCode::SERVICE_UNAVAILABLE,
        "writes_disabled",
    );
    assert_problem(
        post_json(
            &http,
            &readonly_server.url("/mls/v1/groups/grp:adv-bounds/commits"),
            &json!({
                "expected_epoch": 1,
                "commit_blob_b64": b64(b"blocked-commit"),
                "welcomes": []
            }),
        ),
        StatusCode::SERVICE_UNAVAILABLE,
        "writes_disabled",
    );
    assert_problem(
        post_json(
            &http,
            &readonly_server.url("/mls/v1/groups/grp:adv-bounds/messages"),
            &json!({ "epoch": 1, "blob_b64": b64(b"blocked-pm") }),
        ),
        StatusCode::SERVICE_UNAVAILABLE,
        "writes_disabled",
    );

    // Existing group metadata, envelopes, checkpoint, and prune remain accessible while writes are off.
    let group = json_body(
        http.get(readonly_server.url("/mls/v1/groups/grp:adv-bounds"))
            .send()
            .expect("GET group while writes disabled"),
    );
    assert_eq!(group["current_epoch"], 1);
    let cp = json_body(
        http.get(readonly_server.url("/mls/v1/groups/grp:adv-bounds/checkpoint"))
            .send()
            .expect("GET checkpoint while writes disabled"),
    );
    assert_eq!(cp["tree_size"], 1);
    assert_eq!(
        post_json(&http, &readonly_server.url("/mls/v1/prune"), &json!({})).status(),
        StatusCode::OK
    );
}

#[test]
fn multi_connection_sqlite_concurrent_commit_and_consume_races() {
    let dir = tempfile::tempdir().expect("tempdir");
    let db_path = dir.path().join("multi_conn_race.sqlite");

    {
        let mut setup = MlsRelayStore::open(&db_path, enabled_config()).expect("open setup store");
        setup
            .create_group("grp:sqlite-race", PQ_SUITE, T0)
            .expect("create group");
        setup
            .publish_key_package(
                "kp:sqlite-single",
                "bob#sqlite",
                PQ_SUITE,
                &b64(b"sqlite-race-kp"),
                T0,
            )
            .expect("publish kp");
    }

    // Race 1: 8 independent SQLite connections racing BEGIN IMMEDIATE on submit_commit.
    let barrier = Arc::new(Barrier::new(RACE_WORKERS));
    let mut commit_handles = Vec::with_capacity(RACE_WORKERS);
    for worker_id in 0..RACE_WORKERS {
        let path = db_path.clone();
        let barrier = Arc::clone(&barrier);
        commit_handles.push(thread::spawn(move || {
            let mut store = MlsRelayStore::open(&path, enabled_config()).expect("open worker");
            barrier.wait();
            store.submit_commit(
                "grp:sqlite-race",
                0,
                &b64(format!("sqlite-commit-{worker_id}").as_bytes()),
                &[],
                T0 + 5,
            )
        }));
    }

    let mut commit_wins = 0usize;
    let mut commit_conflicts = 0usize;
    for handle in commit_handles {
        match handle.join().expect("sqlite commit worker panicked") {
            Ok(receipt) => {
                assert_eq!(receipt.previous_epoch, 0);
                assert_eq!(receipt.new_epoch, 1);
                commit_wins += 1;
            }
            Err(RelayError::EpochConflict { current_epoch: 1 }) => {
                commit_conflicts += 1;
            }
            Err(other) => panic!("unexpected SQLite commit race error: {other:?}"),
        }
    }
    assert_eq!(commit_wins, 1);
    assert_eq!(commit_conflicts, RACE_WORKERS - 1);

    // Race 2: 8 independent SQLite connections racing BEGIN IMMEDIATE on fetch_and_consume_key_package.
    let kp_barrier = Arc::new(Barrier::new(RACE_WORKERS));
    let mut kp_handles = Vec::with_capacity(RACE_WORKERS);
    for _ in 0..RACE_WORKERS {
        let path = db_path.clone();
        let barrier = Arc::clone(&kp_barrier);
        kp_handles.push(thread::spawn(move || {
            let mut store = MlsRelayStore::open(&path, enabled_config()).expect("open worker");
            barrier.wait();
            store.fetch_and_consume_key_package("bob#sqlite", T0 + 10)
        }));
    }

    let mut kp_wins = 0usize;
    let mut kp_nones = 0usize;
    for handle in kp_handles {
        match handle.join().expect("sqlite kp worker panicked") {
            Ok(Some(rec)) => {
                assert_eq!(rec.kp_id, "kp:sqlite-single");
                assert!(rec.consumed);
                kp_wins += 1;
            }
            Ok(None) => {
                kp_nones += 1;
            }
            Err(other) => panic!("unexpected SQLite KP race error: {other:?}"),
        }
    }
    assert_eq!(kp_wins, 1);
    assert_eq!(kp_nones, RACE_WORKERS - 1);
}

#[test]
fn concurrent_http_commit_and_private_message_race_preserves_epoch_ordering() {
    let server = TestRelayServer::start_in_memory(enabled_config());
    let http = client();

    assert_eq!(
        post_json(
            &http,
            &server.url("/mls/v1/groups"),
            &json!({ "group_id": "grp:msg-vs-commit", "ciphersuite": PQ_SUITE }),
        )
        .status(),
        StatusCode::CREATED
    );

    // 1 commit advancing 0 -> 1 races against 7 private messages targeting epoch 0.
    let barrier = Arc::new(Barrier::new(RACE_WORKERS));
    let mut handles = Vec::with_capacity(RACE_WORKERS);

    // Worker 0 submits the Commit.
    {
        let url = server.url("/mls/v1/groups/grp:msg-vs-commit/commits");
        let barrier = Arc::clone(&barrier);
        handles.push(thread::spawn(move || {
            let worker_http = client();
            let payload = json!({
                "expected_epoch": 0,
                "commit_blob_b64": b64(b"race-commit-0-to-1"),
                "welcomes": []
            });
            barrier.wait();
            let resp = post_json(&worker_http, &url, &payload);
            (true, resp.status(), json_body(resp))
        }));
    }

    // Workers 1..8 submit PrivateMessages for epoch 0.
    for worker_id in 1..RACE_WORKERS {
        let url = server.url("/mls/v1/groups/grp:msg-vs-commit/messages");
        let barrier = Arc::clone(&barrier);
        handles.push(thread::spawn(move || {
            let worker_http = client();
            let payload = json!({
                "epoch": 0,
                "blob_b64": b64(format!("race-pm-e0-w{worker_id}").as_bytes())
            });
            barrier.wait();
            let resp = post_json(&worker_http, &url, &payload);
            (false, resp.status(), json_body(resp))
        }));
    }

    let mut commit_seq = None;
    let mut pm_succeeded_seqs = Vec::new();
    let mut pm_conflicts = 0usize;

    for handle in handles {
        let (is_commit, status, body) = handle.join().expect("worker panicked");
        if is_commit {
            assert_eq!(status, StatusCode::CREATED);
            assert_eq!(body["new_epoch"], 1);
            commit_seq = Some(body["commit_seq"].as_u64().expect("commit_seq"));
        } else if status == StatusCode::CREATED {
            assert_eq!(body["epoch"], 0);
            pm_succeeded_seqs.push(body["seq"].as_u64().expect("pm seq"));
        } else {
            assert_eq!(status, StatusCode::CONFLICT);
            assert_eq!(body["code"], "epoch_conflict");
            assert_eq!(body["current_epoch"], 1);
            pm_conflicts += 1;
        }
    }

    let commit_seq = commit_seq.expect("commit must succeed");
    assert_eq!(pm_succeeded_seqs.len() + pm_conflicts, RACE_WORKERS - 1);

    // Every accepted epoch-0 PrivateMessage MUST be ordered strictly before the Commit.
    for seq in &pm_succeeded_seqs {
        assert!(
            *seq < commit_seq,
            "epoch-0 PrivateMessage seq {seq} must be strictly less than commit_seq {commit_seq}"
        );
    }

    // Merkle checkpoint leaf count must equal 1 commit + accepted private messages.
    let cp = json_body(
        http.get(server.url("/mls/v1/groups/grp:msg-vs-commit/checkpoint"))
            .send()
            .expect("GET checkpoint"),
    );
    assert_eq!(cp["tree_size"], (1 + pm_succeeded_seqs.len()) as u64);
}
