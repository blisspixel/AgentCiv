//! End-to-end tests for Wave 3 PR 3B features and security fixes:
//! - OS keyring custody (`--passphrase-keyring`, `--anchor-keyring`, `keyring-set-passphrase`,
//!   fail-closed `keyring_unavailable`, and `--insecure-plaintext-state` staying unanchored).
//! - Local private petnames (`petname-set`, `petname-list`, `petname-remove`, `receive` annotation,
//!   and proof that petnames never leak to the relay).
//! - Quarantined reader (`receive --quarantine` and offline `quarantine-view --file`).
//! - Offline Tier 2 archive seal export (`export-tier2`, verified directly by `agentciv_archive`).
//! - Security regressions: PQ attestation newline injection refusal, `RelayClient` URL/port/userinfo
//!   hardening, percent-encoding `#` in principal IDs on loopback HTTP, dot-segment rejection, and
//!   world-readable `--pq-key-file` refusal.

use std::fs;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use agentciv_archive::DefaultSealVerifier;
use agentciv_archive::seal::verify_seal_envelope;
use agentciv_host::mls_relay::{MlsRelayStore, RelayConfig};
use agentciv_host::mls_relay_http::{MlsRelayState, router};
use agentciv_mls_client::cli::run_with_backend;
use agentciv_mls_client::custody::{MemorySecretBackend, SecretBackend};
use agentciv_mls_client::pq::{Binding, PqError, PqKey, attest, verify};
use agentciv_mls_client::quarantine::QUARANTINE_FORMAT;
use agentciv_mls_client::relay::{RelayClient, loopback_origin};
use serde_json::{Value, json};
use tokio::net::TcpListener;
use tokio::sync::oneshot;

struct Relay {
    origin: String,
    db: PathBuf,
    stop: Option<oneshot::Sender<()>>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Relay {
    fn start(dir: &Path) -> Self {
        let db = dir.join("relay.sqlite");
        let store = MlsRelayStore::open(
            &db,
            RelayConfig {
                writes_enabled: true,
                retention_seconds: 3600,
            },
        )
        .expect("relay store");
        let (addr_tx, addr_rx) = oneshot::channel();
        let (stop_tx, stop_rx) = oneshot::channel::<()>();
        let thread = std::thread::spawn(move || {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("rt");
            rt.block_on(async move {
                let listener =
                    TcpListener::bind(SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0))
                        .await
                        .expect("bind");
                let addr = listener.local_addr().expect("addr");
                let _ = addr_tx.send(addr);
                let app = router(MlsRelayState::new(store));
                let _ = axum::serve(listener, app)
                    .with_graceful_shutdown(async move {
                        let _ = stop_rx.await;
                    })
                    .await;
            });
        });
        let addr = addr_rx.blocking_recv().expect("addr");
        Self {
            origin: format!("http://127.0.0.1:{}", addr.port()),
            db,
            stop: Some(stop_tx),
            thread: Some(thread),
        }
    }
}

impl Drop for Relay {
    fn drop(&mut self) {
        if let Some(tx) = self.stop.take() {
            let _ = tx.send(());
        }
        if let Some(handle) = self.thread.take() {
            let _ = handle.join();
        }
    }
}

fn write_private(path: &Path, bytes: &[u8]) {
    fs::write(path, bytes).expect("write");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        fs::set_permissions(path, fs::Permissions::from_mode(0o600)).expect("chmod");
    }
}

fn cli(backend: &Arc<MemorySecretBackend>, args: &[&str]) -> agentciv_mls_client::cli::Output {
    let owned: Vec<String> = args.iter().map(|s| (*s).to_owned()).collect();
    run_with_backend(&owned, None, Arc::clone(backend) as Arc<dyn SecretBackend>)
}

fn sample_archive_bundle() -> String {
    include_str!("../../../conformance/fixtures/valid/archive-bundle.json").to_owned()
}

#[test]
fn keyring_custody_rollback_petnames_quarantine_and_tier2_export_work_end_to_end() {
    let root = tempfile::tempdir().expect("tempdir");
    let relay = Relay::start(root.path());
    let backend = Arc::new(MemorySecretBackend::new());

    // Store passphrases in the keyring via `keyring-set-passphrase`.
    let pass_a_file = root.path().join("pass-a");
    let pass_b_file = root.path().join("pass-b");
    let pass_a2_file = root.path().join("pass-a2");
    write_private(&pass_a_file, b"alice-keyring-passphrase-1\n");
    write_private(&pass_b_file, b"bob-keyring-passphrase-2\n");
    write_private(&pass_a2_file, b"alice-rotated-keyring-passphrase-3\n");

    let stored = cli(
        &backend,
        &[
            "keyring-set-passphrase",
            "--account",
            "alice-pass",
            "--passphrase-file",
            pass_a_file.to_str().unwrap(),
        ],
    );
    assert_eq!(stored.exit, 0, "{stored:?}");
    assert_eq!(stored.document["outcome"], "passphrase_stored");
    assert_eq!(stored.document["backend"], "memory");
    assert_eq!(
        cli(
            &backend,
            &[
                "keyring-set-passphrase",
                "--account",
                "bob-pass",
                "--passphrase-file",
                pass_b_file.to_str().unwrap(),
            ]
        )
        .exit,
        0
    );
    assert_eq!(
        cli(
            &backend,
            &[
                "keyring-set-passphrase",
                "--account",
                "alice-pass-2",
                "--passphrase-file",
                pass_a2_file.to_str().unwrap(),
            ]
        )
        .exit,
        0
    );

    // Init Alice (`alice#01` with `#`!) and Bob (`bob#02`) using keyring passphrase + keyring anchor!
    let alice_dir = root.path().join("alice");
    let bob_dir = root.path().join("bob");
    let a_init = cli(
        &backend,
        &[
            "init",
            "--state-dir",
            alice_dir.to_str().unwrap(),
            "--principal",
            "alice#01",
            "--relay",
            &relay.origin,
            "--passphrase-keyring",
            "alice-pass",
            "--anchor-keyring",
            "alice-anchor",
        ],
    );
    assert_eq!(a_init.exit, 0, "{a_init:?}");
    assert_eq!(a_init.document["anchor_store"], "keyring");
    assert!(!root.path().join("alice.anchor").exists());
    let alice_pq_key_id = a_init.document["pq_key"]["key_id"]
        .as_str()
        .unwrap()
        .to_owned();

    // Unencrypted plaintext refuses `--anchor-keyring` (remains unanchored by design).
    let plain_err = cli(
        &backend,
        &[
            "init",
            "--state-dir",
            root.path().join("plain-bad").to_str().unwrap(),
            "--principal",
            "carol",
            "--relay",
            &relay.origin,
            "--insecure-plaintext-state",
            "--anchor-keyring",
            "carol-anchor",
        ],
    );
    assert_eq!(plain_err.exit, 2);
    assert_eq!(plain_err.document["code"], "usage");

    let b_init = cli(
        &backend,
        &[
            "init",
            "--state-dir",
            bob_dir.to_str().unwrap(),
            "--principal",
            "bob#02",
            "--relay",
            &relay.origin,
            "--passphrase-keyring",
            "bob-pass",
            "--anchor-keyring",
            "bob-anchor",
        ],
    );
    assert_eq!(b_init.exit, 0, "{b_init:?}");

    // Snapshot Alice's state.sealed at generation 1 before setting a petname (generation 2).
    let sealed_gen1 = fs::read(alice_dir.join("state.sealed")).expect("read gen1");

    // Local private petnames: set, update, list, check `show`.
    let pet_secret = "MyPrivateNicknameForBob99";
    let p_set = cli(
        &backend,
        &[
            "petname-set",
            "--state-dir",
            alice_dir.to_str().unwrap(),
            "--principal",
            "bob#02",
            "--name",
            pet_secret,
            "--passphrase-keyring",
            "alice-pass",
            "--anchor-keyring",
            "alice-anchor",
        ],
    );
    assert_eq!(p_set.exit, 0, "{p_set:?}");
    assert_eq!(p_set.document["scope"], "local_private_only");
    assert_eq!(p_set.document["replaced"], Value::Null);

    let p_bad = cli(
        &backend,
        &[
            "petname-set",
            "--state-dir",
            alice_dir.to_str().unwrap(),
            "--principal",
            "bob#02",
            "--name",
            "bad\nname",
            "--passphrase-keyring",
            "alice-pass",
            "--anchor-keyring",
            "alice-anchor",
        ],
    );
    assert_eq!(p_bad.exit, 1);
    assert_eq!(p_bad.document["code"], "invalid_petname");

    let p_list = cli(
        &backend,
        &[
            "petname-list",
            "--state-dir",
            alice_dir.to_str().unwrap(),
            "--passphrase-keyring",
            "alice-pass",
            "--anchor-keyring",
            "alice-anchor",
        ],
    );
    assert_eq!(p_list.exit, 0);
    assert_eq!(
        p_list.document["petnames"],
        json!([{"principal": "bob#02", "petname": pet_secret}])
    );

    // Rollback detection through OS keyring anchor: putting back gen1 state.sealed fails closed!
    let sealed_gen2 = fs::read(alice_dir.join("state.sealed")).expect("read gen2");
    fs::write(alice_dir.join("state.sealed"), &sealed_gen1).expect("rewind");
    let rb = cli(
        &backend,
        &[
            "show",
            "--state-dir",
            alice_dir.to_str().unwrap(),
            "--passphrase-keyring",
            "alice-pass",
            "--anchor-keyring",
            "alice-anchor",
        ],
    );
    assert_eq!(rb.exit, 1);
    assert_eq!(rb.document["code"], "state_rollback_detected");
    fs::write(alice_dir.join("state.sealed"), &sealed_gen2).expect("restore gen2");

    // Rekey Alice's state to the second keyring passphrase while keeping the keyring anchor.
    let rekey = cli(
        &backend,
        &[
            "rekey-state",
            "--state-dir",
            alice_dir.to_str().unwrap(),
            "--passphrase-keyring",
            "alice-pass",
            "--new-passphrase-keyring",
            "alice-pass-2",
            "--anchor-keyring",
            "alice-anchor",
        ],
    );
    assert_eq!(rekey.exit, 0, "{rekey:?}");
    assert_eq!(rekey.document["passphrase_changed"], true);

    // Fail-closed when keyring becomes unavailable (headless Linux without Secret Service).
    backend.set_unavailable(true);
    let unavail = cli(
        &backend,
        &[
            "show",
            "--state-dir",
            alice_dir.to_str().unwrap(),
            "--passphrase-keyring",
            "alice-pass-2",
            "--anchor-keyring",
            "alice-anchor",
        ],
    );
    assert_eq!(unavail.exit, 1);
    assert_eq!(unavail.document["code"], "keyring_unavailable");
    backend.set_unavailable(false);

    // Group messaging with `#`-bearing principals (`alice#01`, `bob#02`) + petname + quarantine!
    assert_eq!(
        cli(
            &backend,
            &[
                "create-group",
                "--state-dir",
                alice_dir.to_str().unwrap(),
                "--group-id",
                "room.custody",
                "--passphrase-keyring",
                "alice-pass-2",
                "--anchor-keyring",
                "alice-anchor",
            ]
        )
        .exit,
        0
    );
    assert_eq!(
        cli(
            &backend,
            &[
                "publish-key-package",
                "--state-dir",
                bob_dir.to_str().unwrap(),
                "--passphrase-keyring",
                "bob-pass",
                "--anchor-keyring",
                "bob-anchor",
            ]
        )
        .exit,
        0
    );
    assert_eq!(
        cli(
            &backend,
            &[
                "add",
                "--state-dir",
                alice_dir.to_str().unwrap(),
                "--principal",
                "bob#02",
                "--passphrase-keyring",
                "alice-pass-2",
                "--anchor-keyring",
                "alice-anchor",
            ]
        )
        .exit,
        0
    );
    // Bob (`bob#02`) fetches Welcomes through `/mls/v1/welcomes/bob%2302?after_seq=...`!
    let b_join = cli(
        &backend,
        &[
            "join",
            "--state-dir",
            bob_dir.to_str().unwrap(),
            "--passphrase-keyring",
            "bob-pass",
            "--anchor-keyring",
            "bob-anchor",
        ],
    );
    assert_eq!(b_join.exit, 0, "{b_join:?}");
    // Exchange attestations, then Bob sends a message.
    assert_eq!(
        cli(
            &backend,
            &[
                "receive",
                "--state-dir",
                bob_dir.to_str().unwrap(),
                "--passphrase-keyring",
                "bob-pass",
                "--anchor-keyring",
                "bob-anchor",
            ]
        )
        .exit,
        0
    );
    assert_eq!(
        cli(
            &backend,
            &[
                "receive",
                "--state-dir",
                alice_dir.to_str().unwrap(),
                "--passphrase-keyring",
                "alice-pass-2",
                "--anchor-keyring",
                "alice-anchor",
            ]
        )
        .exit,
        0
    );
    assert_eq!(
        cli(
            &backend,
            &[
                "send",
                "--state-dir",
                bob_dir.to_str().unwrap(),
                "--text",
                "hello with quarantine",
                "--passphrase-keyring",
                "bob-pass",
                "--anchor-keyring",
                "bob-anchor",
            ]
        )
        .exit,
        0
    );

    // Live `receive --quarantine` wraps Bob's message in CaMeL-Lite provenance + Alice's petname!
    let q_recv = cli(
        &backend,
        &[
            "receive",
            "--state-dir",
            alice_dir.to_str().unwrap(),
            "--quarantine",
            "--passphrase-keyring",
            "alice-pass-2",
            "--anchor-keyring",
            "alice-anchor",
        ],
    );
    assert_eq!(q_recv.exit, 0, "{q_recv:?}");
    assert_eq!(q_recv.document["format"], QUARANTINE_FORMAT);
    assert_eq!(q_recv.document["content_trust"], "untrusted_peer_text");
    assert_eq!(q_recv.document["outside_systems"], "not_granted");
    assert_eq!(q_recv.document["treat_as_data_only"], true);
    let q_app = q_recv.document["events"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["kind"] == "application")
        .expect("app event");
    assert_eq!(q_app["sender"], "bob#02");
    assert_eq!(q_app["sender_petname"], pet_secret);
    assert_eq!(q_app["text"], "hello with quarantine");
    assert_eq!(q_app["treat_as_data_only"], true);

    // Proof that Alice's local petname NEVER appeared in the relay database!
    let relay_bytes = fs::read(&relay.db).expect("read relay db");
    assert!(
        !relay_bytes
            .windows(pet_secret.len())
            .any(|w| w == pet_secret.as_bytes()),
        "local petname must never appear in relay storage"
    );

    // Offline `quarantine-view --file` works without state-dir or passphrase.
    assert_eq!(
        cli(
            &backend,
            &[
                "send",
                "--state-dir",
                bob_dir.to_str().unwrap(),
                "--text",
                "second message for offline quarantine",
                "--passphrase-keyring",
                "bob-pass",
                "--anchor-keyring",
                "bob-anchor",
            ]
        )
        .exit,
        0
    );
    let plain_recv = cli(
        &backend,
        &[
            "receive",
            "--state-dir",
            alice_dir.to_str().unwrap(),
            "--passphrase-keyring",
            "alice-pass-2",
            "--anchor-keyring",
            "alice-anchor",
        ],
    );
    assert_eq!(plain_recv.exit, 0);
    assert_eq!(
        plain_recv.document["events"][0]["sender_petname"],
        pet_secret
    );
    let saved_recv_path = root.path().join("saved-receive.json");
    fs::write(&saved_recv_path, plain_recv.document.to_string()).expect("write");
    let offline_q = cli(
        &backend,
        &[
            "quarantine-view",
            "--file",
            saved_recv_path.to_str().unwrap(),
        ],
    );
    assert_eq!(offline_q.exit, 0, "{offline_q:?}");
    assert_eq!(offline_q.document["outcome"], "quarantined");
    assert_eq!(offline_q.document["format"], QUARANTINE_FORMAT);
    assert_eq!(
        offline_q.document["report"]["input_authentication"],
        "not_established_by_offline_projection"
    );

    // Remove petname and verify removal.
    let p_rem = cli(
        &backend,
        &[
            "petname-remove",
            "--state-dir",
            alice_dir.to_str().unwrap(),
            "--principal",
            "bob#02",
            "--passphrase-keyring",
            "alice-pass-2",
            "--anchor-keyring",
            "alice-anchor",
        ],
    );
    assert_eq!(p_rem.exit, 0);
    assert_eq!(p_rem.document["removed"], pet_secret);

    // Offline Tier 2 export: sign a participant-selected archive bundle and verify with agentciv-archive!
    let bundle_path = root.path().join("tier2-bundle.json");
    let seal_path = root.path().join("tier2-bundle.seal.json");
    let bundle_text = sample_archive_bundle();
    fs::write(&bundle_path, &bundle_text).expect("write bundle");
    let exported = cli(
        &backend,
        &[
            "export-tier2",
            "--state-dir",
            alice_dir.to_str().unwrap(),
            "--bundle",
            bundle_path.to_str().unwrap(),
            "--out",
            seal_path.to_str().unwrap(),
            "--note",
            "explicit tier2 export",
            "--passphrase-keyring",
            "alice-pass-2",
            "--anchor-keyring",
            "alice-anchor",
        ],
    );
    assert_eq!(exported.exit, 0, "{exported:?}");
    assert_eq!(exported.document["outcome"], "exported_tier2");
    assert_eq!(exported.document["key_id"], alice_pq_key_id);
    assert_eq!(exported.document["self_verified"], true);
    assert_eq!(exported.document["mls_history_exported"], false);
    assert_eq!(exported.document["authority_transferred"], false);

    // Refuses to overwrite an existing seal file.
    let overwrite = cli(
        &backend,
        &[
            "export-tier2",
            "--state-dir",
            alice_dir.to_str().unwrap(),
            "--bundle",
            bundle_path.to_str().unwrap(),
            "--out",
            seal_path.to_str().unwrap(),
            "--passphrase-keyring",
            "alice-pass-2",
            "--anchor-keyring",
            "alice-anchor",
        ],
    );
    assert_eq!(overwrite.exit, 1);
    assert_eq!(overwrite.document["code"], "output_exists");

    // Verify the detached seal directly using `agentciv_archive::seal::verify_seal_envelope`!
    let seal_text = fs::read_to_string(&seal_path).expect("read seal");
    let report =
        verify_seal_envelope(&bundle_text, &seal_text, &DefaultSealVerifier).expect("verify seal");
    assert!(report.valid);
    assert_eq!(report.key_id, alice_pq_key_id);
    assert_eq!(report.bundle_sha256, exported.document["bundle_sha256"]);
}

#[test]
fn wave3_security_regressions_refuse_injection_bad_urls_and_loose_key_files() {
    // 1. PQ attestation refuses newline injection in group_id or principal.
    let key = PqKey::generate("2026-12-08T00:00:00Z").expect("pq key");
    let bad_group = Binding {
        group_id: "room\nepoch=99",
        suite: 0x0010,
        epoch: 1,
        principal: "alice",
        mls_signature_key: &[1; 32],
        exported: &[2; 32],
    };
    assert_eq!(attest(&key, &bad_group), Err(PqError::AttestationInvalid));
    assert_eq!(
        verify(b"anything", &bad_group),
        Err(PqError::AttestationInvalid)
    );

    let bad_principal = Binding {
        group_id: "room.ok",
        suite: 0x0010,
        epoch: 1,
        principal: "alice\nkey_id=00",
        mls_signature_key: &[1; 32],
        exported: &[2; 32],
    };
    assert_eq!(
        attest(&key, &bad_principal),
        Err(PqError::AttestationInvalid)
    );

    // 2. loopback_origin refuses empty userinfo (`http://@127.0.0.1:8787`) and port 0.
    assert!(loopback_origin("http://@127.0.0.1:8787").is_err());
    assert!(loopback_origin("http://127.0.0.1:0").is_err());
    assert!(loopback_origin("http://127.0.0.1:8787").is_ok());

    // 3. RelayClient refuses dot-segment path traversal in group_id and principal.
    let client = RelayClient::loopback("http://127.0.0.1:8787", Duration::from_secs(1)).unwrap();
    assert!(client.group("..").is_err());
    assert!(client.group(".").is_err());
    assert!(client.welcomes("..", 0).is_err());

    // 4. World-readable `--pq-key-file` is refused on Unix.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;

        use agentciv_archive::SealAlgorithm;
        use agentciv_archive::issue::SealKey;
        let root = tempfile::tempdir().expect("tempdir");
        let pq_path = root.path().join("loose.key");
        let seal_key =
            SealKey::generate(SealAlgorithm::Ed25519MlDsa65, "2026-12-08T00:00:00Z").expect("key");
        fs::write(&pq_path, seal_key.to_key_file().as_bytes()).expect("write");
        fs::set_permissions(&pq_path, fs::Permissions::from_mode(0o644)).expect("chmod 644");
        let backend = Arc::new(MemorySecretBackend::new());
        let out = cli(
            &backend,
            &[
                "init",
                "--state-dir",
                root.path().join("alice").to_str().unwrap(),
                "--principal",
                "alice",
                "--relay",
                "http://127.0.0.1:8787",
                "--pq-key-file",
                pq_path.to_str().unwrap(),
                "--insecure-plaintext-state",
            ],
        );
        assert_eq!(out.exit, 1);
        assert_eq!(out.document["code"], "pq_key_permissions_invalid");
    }
}

#[test]
fn export_tier2_refuses_state_dir_output_and_receive_bounds_welcome_flood() {
    use std::io::{Read as _, Write as _};
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    let root = tempfile::tempdir().expect("tempdir");
    let backend = Arc::new(MemorySecretBackend::new());

    // 1. Malicious relay serving endless `welcome` envelopes on every poll.
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind mock relay");
    let addr = listener.local_addr().expect("addr");
    listener.set_nonblocking(true).expect("nonblocking");
    let stop = Arc::new(AtomicBool::new(false));
    let polls = Arc::new(AtomicUsize::new(0));
    let stop_flag = Arc::clone(&stop);
    let poll_count = Arc::clone(&polls);
    let relay_handle = std::thread::spawn(move || {
        while !stop_flag.load(Ordering::Relaxed) {
            match listener.accept() {
                Ok((mut stream, _)) => {
                    let _ = stream.set_nonblocking(false);
                    let mut buf = [0u8; 8192];
                    if let Ok(n) = stream.read(&mut buf) {
                        let req = String::from_utf8_lossy(&buf[..n]);
                        let first = req.lines().next().unwrap_or("");
                        let (status, body) = if first.starts_with("POST /mls/v1/groups ") {
                            (
                                200,
                                json!({
                                    "group_id": "flood.room",
                                    "ciphersuite": "0x0010",
                                    "current_epoch": 0,
                                    "expires_at": 2_000_000_000i64
                                })
                                .to_string(),
                            )
                        } else if first.starts_with("POST /mls/v1/groups/flood.room/messages") {
                            (
                                200,
                                json!({
                                    "seq": 1,
                                    "group_id": "flood.room",
                                    "kind": "private_message",
                                    "epoch": 0,
                                    "recipient_id": null,
                                    "blob_b64": "",
                                    "blob_sha256": "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
                                })
                                .to_string(),
                            )
                        } else if first.starts_with("GET /mls/v1/groups/flood.room/envelopes") {
                            let call = poll_count.fetch_add(1, Ordering::SeqCst);
                            let base = (call * 50) as u64;
                            let envelopes: Vec<Value> = (1..=50)
                                .map(|i| {
                                    json!({
                                        "seq": base + i,
                                        "group_id": "flood.room",
                                        "kind": "welcome",
                                        "epoch": 0,
                                        "recipient_id": null,
                                        "blob_b64": "",
                                        "blob_sha256": "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
                                    })
                                })
                                .collect();
                            (200, json!({"envelopes": envelopes}).to_string())
                        } else {
                            (404, json!({"error": "not_found"}).to_string())
                        };
                        let resp = format!(
                            "HTTP/1.1 {status} OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                            body.len()
                        );
                        let _ = stream.write_all(resp.as_bytes());
                        let _ = stream.flush();
                    }
                }
                Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(5));
                }
                Err(_) => break,
            }
        }
    });

    let origin = format!("http://{addr}");
    let alice_dir = root.path().join("alice");
    let init = cli(
        &backend,
        &[
            "init",
            "--state-dir",
            alice_dir.to_str().unwrap(),
            "--principal",
            "alice",
            "--relay",
            &origin,
            "--insecure-plaintext-state",
        ],
    );
    assert_eq!(init.exit, 0, "{init:?}");
    let create = cli(
        &backend,
        &[
            "create-group",
            "--state-dir",
            alice_dir.to_str().unwrap(),
            "--group-id",
            "flood.room",
            "--insecure-plaintext-state",
        ],
    );
    assert_eq!(create.exit, 0, "{create:?}");

    // `receive` must terminate within the per-receive envelope budget (`more: true`) rather than
    // looping forever on skipped `welcome` envelopes.
    let recv = cli(
        &backend,
        &[
            "receive",
            "--state-dir",
            alice_dir.to_str().unwrap(),
            "--insecure-plaintext-state",
        ],
    );
    stop.store(true, Ordering::Relaxed);
    let _ = relay_handle.join();
    assert_eq!(recv.exit, 0, "{recv:?}");
    assert_eq!(recv.document["more"], true);
    // MAX_EVENTS_PER_RECEIVE = 200 and each page serves 50 envelopes -> exactly 4 polls.
    assert_eq!(
        polls.load(Ordering::SeqCst),
        4,
        "receive should stop at MAX_EVENTS_PER_RECEIVE (200 / 50 = 4 polls)"
    );

    // 2. `export-tier2 --out` targeting inside `--state-dir` (directly or via `..`) is refused.
    let bundle_path = root.path().join("bundle.json");
    fs::write(&bundle_path, sample_archive_bundle()).expect("write bundle");
    let inside_out = alice_dir.join("sneaky.seal.json");
    let traversal_out = alice_dir.join("..").join("alice").join("sneaky2.seal.json");
    for bad_out in [&inside_out, &traversal_out] {
        let out = cli(
            &backend,
            &[
                "export-tier2",
                "--state-dir",
                alice_dir.to_str().unwrap(),
                "--bundle",
                bundle_path.to_str().unwrap(),
                "--out",
                bad_out.to_str().unwrap(),
                "--insecure-plaintext-state",
            ],
        );
        assert_eq!(out.exit, 1, "{out:?}");
        assert_eq!(out.document["code"], "state_path_invalid", "{out:?}");
        assert!(!inside_out.exists());
    }
}
