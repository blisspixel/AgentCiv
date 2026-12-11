//! End-to-end MLS client tests against the in-process untrusted `mls-relay/0.1-draft` router.

use std::fs;
use std::net::SocketAddr;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::mpsc;
use std::thread;

use agentciv_host::mls_relay::{DEFAULT_RETENTION_SECONDS, MlsRelayStore, RelayConfig};
use agentciv_host::mls_relay_http::{self, MlsRelayState};
use agentciv_mls_client::relay::{Envelope, is_epoch_conflict};
use agentciv_mls_client::session::Received;
use agentciv_mls_client::{
    ClientError, Incoming, Member, RelayClient, Session, Suite, encode_base64,
};
use sha2::{Digest, Sha256};
use tokio::net::TcpListener;
use tokio::sync::oneshot;

const T0: i64 = 1_764_300_000;
const GROUP: &str = "room.relay-test";

struct Relay {
    base_url: String,
    clock: Arc<AtomicI64>,
    shutdown: Option<oneshot::Sender<()>>,
    handle: Option<thread::JoinHandle<()>>,
}

impl Relay {
    fn start(db: Option<&Path>, writes_enabled: bool) -> Self {
        let config = RelayConfig {
            writes_enabled,
            retention_seconds: DEFAULT_RETENTION_SECONDS,
        };
        let store = match db {
            Some(path) => MlsRelayStore::open(path, config),
            None => MlsRelayStore::open_in_memory(config),
        }
        .expect("open relay store");
        let clock = Arc::new(AtomicI64::new(T0));
        let clock_for_state = Arc::clone(&clock);
        let state =
            MlsRelayState::with_clock(store, move || clock_for_state.load(Ordering::SeqCst));
        let app = mls_relay_http::router(state);
        let (addr_tx, addr_rx) = mpsc::channel::<SocketAddr>();
        let (shutdown_tx, shutdown_rx) = oneshot::channel::<()>();
        let handle = thread::spawn(move || {
            let runtime = tokio::runtime::Builder::new_multi_thread()
                .worker_threads(2)
                .enable_all()
                .build()
                .expect("tokio runtime");
            runtime.block_on(async move {
                let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
                addr_tx
                    .send(listener.local_addr().expect("addr"))
                    .expect("send addr");
                axum::serve(listener, app)
                    .with_graceful_shutdown(async move {
                        let _ = shutdown_rx.await;
                    })
                    .await
                    .expect("serve");
            });
        });
        let addr = addr_rx.recv().expect("relay address");
        Self {
            base_url: format!("http://{addr}"),
            clock,
            shutdown: Some(shutdown_tx),
            handle: Some(handle),
        }
    }

    fn session(&self, name: &str) -> Session {
        let seed: [u8; 32] = Sha256::digest(format!("agentciv-mls-client relay {name}")).into();
        Session::new(
            Member::new(name, seed).expect("member"),
            RelayClient::new(&self.base_url).expect("relay client"),
        )
    }

    fn advance(&self, seconds: i64) {
        self.clock.fetch_add(seconds, Ordering::SeqCst);
    }
}

impl Drop for Relay {
    fn drop(&mut self) {
        if let Some(tx) = self.shutdown.take() {
            let _ = tx.send(());
        }
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

fn applications(received: &[Received]) -> Vec<(String, Vec<u8>)> {
    received
        .iter()
        .filter_map(|item| match &item.outcome {
            Ok(Incoming::Application {
                sender, plaintext, ..
            }) => Some((sender.clone(), plaintext.clone())),
            _ => None,
        })
        .collect()
}

fn invite(owner: &mut Session, guest: &mut Session) {
    guest
        .publish_key_package(owner.member().suite().unwrap())
        .unwrap();
    owner.add(guest.member().principal()).unwrap();
    guest.join().unwrap();
}

#[test]
fn one_to_one_and_group_traffic_leave_no_plaintext_on_the_relay() {
    for suite in Suite::ALL {
        one_to_one_and_group_traffic_leave_no_plaintext_on_the_relay_in(suite);
    }
}

fn one_to_one_and_group_traffic_leave_no_plaintext_on_the_relay_in(suite: Suite) {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("relay.sqlite3");
    let marker = b"PLAINTEXT-MARKER-7f3a";
    {
        let relay = Relay::start(Some(&db), true);
        let info = RelayClient::new(&relay.base_url).unwrap().info().unwrap();
        assert!(info.writes_enabled);
        assert!(
            info.supported_ciphersuites
                .iter()
                .any(|name| name == suite.name())
        );

        let mut alice = relay.session("alice");
        let mut bob = relay.session("bob");
        let mut carol = relay.session("carol");
        alice.create_group(GROUP, suite).unwrap();
        invite(&mut alice, &mut bob);
        assert_eq!(bob.group_id().unwrap(), GROUP);
        assert_eq!(
            alice.member().safety_number().unwrap(),
            bob.member().safety_number().unwrap()
        );

        let mut text = marker.to_vec();
        text.extend_from_slice(b" from alice");
        alice.send(&text).unwrap();
        let received = bob.sync().unwrap();
        assert_eq!(
            applications(&received),
            vec![("alice".to_owned(), text.clone())]
        );

        // Grow to three members; the existing member applies the add Commit from the relay.
        invite(&mut alice, &mut carol);
        let received = bob.sync().unwrap();
        assert!(matches!(
            received[0].outcome,
            Ok(Incoming::Commit {
                epoch: 2,
                removed_self: false
            })
        ));
        let mut reply = marker.to_vec();
        reply.extend_from_slice(b" from carol");
        carol.send(&reply).unwrap();
        assert_eq!(
            applications(&alice.sync().unwrap()),
            vec![("carol".to_owned(), reply.clone())]
        );
        assert_eq!(
            applications(&bob.sync().unwrap()),
            vec![("carol".to_owned(), reply)]
        );
        // The joiner does not see traffic from before its epoch.
        assert!(applications(&carol.sync().unwrap()).is_empty());
        let group = alice.relay().group(GROUP).unwrap();
        assert_eq!(group.current_epoch, 2);
        assert_eq!(group.ciphersuite, suite.name());
        // With the connection open the recently written pages are still in the WAL.
        // The visible group ID is a positive control for reading actual traffic.
        let wal = fs::read(db.with_extension("sqlite3-wal")).unwrap();
        assert_group_metadata_without_marker(&wal, marker);
    }
    // After the final connection closes, SQLite checkpoints those pages into the database.
    let checkpointed = fs::read(&db).unwrap();
    assert_group_metadata_without_marker(&checkpointed, marker);
    for entry in fs::read_dir(dir.path()).unwrap() {
        let bytes = fs::read(entry.unwrap().path()).unwrap();
        assert!(!bytes.windows(marker.len()).any(|window| window == marker));
    }
}

fn assert_group_metadata_without_marker(bytes: &[u8], marker: &[u8]) {
    assert!(
        bytes
            .windows(GROUP.len())
            .any(|window| window == GROUP.as_bytes())
    );
    assert!(!bytes.windows(marker.len()).any(|window| window == marker));
}

#[test]
fn removed_member_cannot_read_the_next_epoch_through_the_relay() {
    for suite in Suite::ALL {
        removed_member_cannot_read_the_next_epoch_through_the_relay_in(suite);
    }
}

fn removed_member_cannot_read_the_next_epoch_through_the_relay_in(suite: Suite) {
    let relay = Relay::start(None, true);
    let mut alice = relay.session("alice");
    let mut bob = relay.session("bob");
    let mut carol = relay.session("carol");
    alice.create_group(GROUP, suite).unwrap();
    invite(&mut alice, &mut bob);
    invite(&mut alice, &mut carol);
    bob.sync().unwrap();

    let receipt = alice.remove("bob").unwrap();
    assert_eq!(receipt.new_epoch, 3);
    alice.send(b"after bob left").unwrap();

    let received = bob.sync().unwrap();
    assert_eq!(received.len(), 2);
    assert_eq!(
        received[0].outcome,
        Ok(Incoming::Commit {
            epoch: 3,
            removed_self: true
        })
    );
    assert_eq!(received[1].outcome, Err(ClientError::NotInGroup));
    assert!(!bob.member().is_active());
    assert_eq!(bob.send(b"x"), Err(ClientError::NotInGroup));

    let received = carol.sync().unwrap();
    assert_eq!(
        applications(&received),
        vec![("alice".to_owned(), b"after bob left".to_vec())]
    );
}

#[test]
fn concurrent_commits_lose_cleanly_and_recover() {
    for suite in Suite::ALL {
        concurrent_commits_lose_cleanly_and_recover_in(suite);
    }
}

fn concurrent_commits_lose_cleanly_and_recover_in(suite: Suite) {
    let relay = Relay::start(None, true);
    let mut alice = relay.session("alice");
    let mut bob = relay.session("bob");
    alice.create_group(GROUP, suite).unwrap();
    invite(&mut alice, &mut bob);

    // Both build a Commit on epoch 1. Alice's lands first; Bob's is refused by the relay.
    let bob_pending = bob.member_mut().self_update().unwrap();
    alice.update().unwrap();
    let error = bob.submit(bob_pending).unwrap_err();
    assert!(is_epoch_conflict(&error), "{error:?}");
    assert_eq!(bob.member().epoch().unwrap(), 1);

    // Bob catches up from the relay, then his retried Commit succeeds.
    let received = bob.sync().unwrap();
    assert_eq!(
        received[0].outcome,
        Ok(Incoming::Commit {
            epoch: 2,
            removed_self: false
        })
    );
    bob.update().unwrap();
    alice.sync().unwrap();
    assert_eq!(alice.member().epoch().unwrap(), 3);
    assert_eq!(
        alice.member().safety_number().unwrap(),
        bob.member().safety_number().unwrap()
    );

    // A message for a stale epoch is refused by the relay.
    let stale = alice.member_mut().encrypt(b"stale").unwrap();
    let error = alice.relay().submit_message(GROUP, 1, &stale).unwrap_err();
    assert!(is_epoch_conflict(&error));
}

#[test]
fn forged_envelopes_from_a_member_are_reported_without_stalling_the_reader() {
    for suite in Suite::ALL {
        forged_envelopes_from_a_member_are_reported_without_stalling_the_reader_in(suite);
    }
}

fn forged_envelopes_from_a_member_are_reported_without_stalling_the_reader_in(suite: Suite) {
    let relay = Relay::start(None, true);
    let mut alice = relay.session("alice");
    let mut bob = relay.session("bob");
    alice.create_group(GROUP, suite).unwrap();
    invite(&mut alice, &mut bob);

    // A participant with relay write access posts garbage and a bit-flipped ciphertext.
    let real = alice.member_mut().encrypt(b"genuine").unwrap();
    let mut forged = real.clone();
    let last = forged.len() - 1;
    forged[last] ^= 0x01;
    let client = RelayClient::new(&relay.base_url).unwrap();
    client.submit_message(GROUP, 1, b"not mls at all").unwrap();
    client.submit_message(GROUP, 1, &forged).unwrap();
    client.submit_message(GROUP, 1, &real).unwrap();

    let received = bob.sync().unwrap();
    assert_eq!(received.len(), 3);
    assert!(matches!(
        received[0].outcome,
        Err(ClientError::MalformedMessage(_))
    ));
    assert!(matches!(received[1].outcome, Err(ClientError::Rejected(_))));
    assert_eq!(
        applications(&received),
        vec![("alice".to_owned(), b"genuine".to_vec())]
    );
    assert!(received.iter().all(|item| item.kind == "private_message"));
}

#[test]
fn key_packages_are_single_use_and_bound_to_their_principal() {
    for suite in Suite::ALL {
        key_packages_are_single_use_and_bound_to_their_principal_in(suite);
    }
}

fn key_packages_are_single_use_and_bound_to_their_principal_in(suite: Suite) {
    let relay = Relay::start(None, true);
    let mut alice = relay.session("alice");
    let bob = relay.session("bob");
    let mallory = relay.session("mallory");
    alice.create_group(GROUP, suite).unwrap();

    // No KeyPackage published yet.
    assert_eq!(alice.add("bob").unwrap_err().code(), "not_found");
    bob.publish_key_package(suite).unwrap();
    // Mallory publishes her own KeyPackage under Bob's principal_id.
    let mallory_kp = mallory.member().key_package(suite).unwrap();
    alice
        .relay()
        .publish_key_package("kp-mallory-as-bob", "bob", suite, &mallory_kp)
        .unwrap();
    // The relay hands out Bob's first; the second claim gets Mallory's, which is refused.
    alice.add("bob").unwrap();
    assert_eq!(
        alice.add("bob").unwrap_err(),
        ClientError::KeyPackageIdentityMismatch
    );
    assert_eq!(alice.add("bob").unwrap_err().code(), "not_found");
    assert_eq!(alice.member().epoch().unwrap(), 1);
}

#[test]
fn a_key_package_of_another_suite_never_joins_the_group() {
    let relay = Relay::start(None, true);
    let mut alice = relay.session("alice");
    let mut bob = relay.session("bob");
    alice.create_group(GROUP, Suite::Hybrid).unwrap();
    let mismatch = ClientError::CiphersuiteMismatch {
        group: Suite::Hybrid.id(),
        key_package: Suite::Classical.id(),
    };

    // The relay hands out whatever Bob published; a classical KeyPackage is refused, and spent.
    bob.publish_key_package(Suite::Classical).unwrap();
    assert_eq!(alice.add("bob").unwrap_err(), mismatch);
    assert_eq!(alice.add("bob").unwrap_err().code(), "not_found");

    // A relay tag that misstates the bytes is caught by the suite inside the KeyPackage.
    let classical = bob.member().key_package(Suite::Classical).unwrap();
    bob.relay()
        .publish_key_package("kp-mislabelled", "bob", Suite::Hybrid, &classical)
        .unwrap();
    assert_eq!(alice.add("bob").unwrap_err(), mismatch);

    // A tag this client does not offer is refused before the bytes are read.
    let hybrid = bob.member().key_package(Suite::Hybrid).unwrap();
    let response = reqwest::blocking::Client::new()
        .post(format!("{}/mls/v1/key-packages", relay.base_url))
        .header("content-type", "application/json")
        .body(
            serde_json::json!({"kp_id": "kp-other-tag", "principal_id": "bob",
                "ciphersuite": "MLS_256_X25519MLKEM768_AES256GCM_SHA512_MLDSA65",
                "blob_b64": encode_base64(&hybrid)})
            .to_string(),
        )
        .send()
        .unwrap();
    assert!(response.status().is_success());
    assert_eq!(
        alice.add("bob").unwrap_err().code(),
        "unexpected_ciphersuite"
    );
    assert_eq!(alice.member().epoch().unwrap(), 0);
    assert!(!alice.member().has_pending_commit());

    // A KeyPackage of the group's suite adds Bob; both see the hybrid suite.
    invite(&mut alice, &mut bob);
    assert_eq!(bob.member().suite(), Ok(Suite::Hybrid));
    assert_eq!(alice.member().members().unwrap(), ["alice", "bob"]);
}

#[test]
fn relay_retention_expires_groups_key_packages_and_envelopes_after_24_hours() {
    for suite in Suite::ALL {
        relay_retention_expires_groups_key_packages_and_envelopes_after_24_hours_in(suite);
    }
}

fn relay_retention_expires_groups_key_packages_and_envelopes_after_24_hours_in(suite: Suite) {
    let relay = Relay::start(None, true);
    let mut alice = relay.session("alice");
    let mut bob = relay.session("bob");
    let carol = relay.session("carol");
    alice.create_group(GROUP, suite).unwrap();
    invite(&mut alice, &mut bob);
    alice.send(b"ephemeral").unwrap();
    carol.publish_key_package(suite).unwrap();

    relay.advance(DEFAULT_RETENTION_SECONDS - 1);
    assert_eq!(applications(&bob.sync().unwrap()).len(), 1);

    relay.advance(2);
    assert_eq!(bob.sync().unwrap_err().code(), "not_found");
    assert_eq!(alice.send(b"late").unwrap_err().code(), "not_found");
    assert_eq!(alice.relay().group(GROUP).unwrap_err().code(), "not_found");
    assert_eq!(alice.add("carol").unwrap_err().code(), "not_found");
    let pruned = alice.relay().prune().unwrap();
    assert!(pruned["envelopes_deleted"].as_u64().unwrap() >= 3);
    assert_eq!(pruned["groups_deleted"], 1);
}

#[test]
fn relay_failures_are_typed() {
    let relay = Relay::start(None, false);
    let alice = relay.session("alice");
    let info = alice.relay().info().unwrap();
    assert!(!info.writes_enabled);
    assert_eq!(info.profile, "mls-relay/0.1-draft");
    let error = alice.publish_key_package(Suite::DEFAULT).unwrap_err();
    assert_eq!(
        error,
        ClientError::Relay {
            status: Some(503),
            code: "writes_disabled".to_owned()
        }
    );
    let mut alice = alice;
    assert_eq!(
        alice
            .create_group(GROUP, Suite::DEFAULT)
            .unwrap_err()
            .code(),
        "writes_disabled"
    );
    assert_eq!(alice.sync().unwrap_err(), ClientError::NotInGroup);
    assert_eq!(alice.join().unwrap_err().code(), "no_welcome");

    let unreachable = RelayClient::new("http://127.0.0.1:9").unwrap();
    assert_eq!(unreachable.info().unwrap_err().code(), "relay_unreachable");

    // Envelope integrity is re-checked client-side.
    let envelope = Envelope {
        seq: 1,
        group_id: GROUP.to_owned(),
        kind: "private_message".to_owned(),
        epoch: 0,
        recipient_id: None,
        blob_b64: encode_base64(b"bytes"),
        blob_sha256: "0".repeat(64),
    };
    assert_eq!(envelope.blob().unwrap_err().code(), "blob_digest_mismatch");
    let bad_base64 = Envelope {
        blob_b64: "AB==".to_owned(),
        ..envelope.clone()
    };
    assert_eq!(bad_base64.blob().unwrap_err().code(), "invalid_blob");
    let good = Envelope {
        blob_sha256: Sha256::digest(b"bytes")
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect(),
        ..envelope
    };
    assert_eq!(good.blob().unwrap(), b"bytes");
}
