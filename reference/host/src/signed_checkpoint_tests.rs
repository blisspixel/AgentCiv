//! Signed checkpoint heads on loopback: the host signs with an operator-supplied key, a witness
//! cosigns after its own consistency check, and the reader's checks decide what is accepted.
//!
//! Every key here is derived from a fixed label and exists only in this test code. Nothing in
//! this file is a real room or witness key, and nothing leaves loopback.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use agentciv_archive::checkpoint_head::HEAD_VERSION;
use agentciv_archive::issue::{SealKey, files::write_new};
use agentciv_archive::seal::SealAlgorithm;
use agentciv_archive::{DefaultSealVerifier, PQ_SEAL_ENABLED};
use agentciv_reader::checkpoint::{
    Checkpoint, HeadPolicy, HeadRelation, SignedHead, SignedHeadError, SplitViewKind,
    compare_signed_heads, empty_root_hash, parse_signed_head,
    verify_signed_head_with_default_verifier, witness_cosign,
};
use reqwest::blocking::Client;
use serde_json::{Value, json};

use crate::checkpoint_tests::{body_json, config_in, decode_proof, submit_msg};
use crate::merkle::sha256_bytes;
use crate::signature::SignatureAlg;
use crate::{HostConfig, HostError, TestHost, Visibility, load_config, peers, start_host};

const WORLD: &str = "civ:merkle-test";
const KEY_CREATED: &str = "2026-12-01T00:00:00Z";
const NOW: i64 = 1_796_083_200;

fn test_key(alg: SealAlgorithm, label: &str) -> SealKey {
    let seed = sha256_bytes(label.as_bytes());
    let private = match alg {
        SealAlgorithm::Ed25519MlDsa65 => [seed, seed].concat(),
        _ => seed.to_vec(),
    };
    SealKey::from_private_key(alg, &private, KEY_CREATED).expect("test key")
}

fn ed_key(label: &str) -> SealKey {
    test_key(SealAlgorithm::Ed25519, label)
}

fn write_key(dir: &Path, name: &str, key: &SealKey) -> PathBuf {
    let path = dir.join(name);
    write_new(&path, key.to_key_file().as_bytes(), true).expect("key file");
    path
}

fn signing_config(dir: &Path, key: &SealKey) -> HostConfig {
    HostConfig {
        checkpoint_signing_key: Some(write_key(dir, "checkpoint-key.json", key)),
        ..config_in(dir)
    }
}

fn start(rt: &tokio::runtime::Runtime, config: HostConfig) -> Result<TestHost, HostError> {
    rt.block_on(start_host(config, &[], Arc::new(|| NOW)))
}

fn base_of(host: &TestHost) -> String {
    host.discovery
        .strip_suffix("/.well-known/agentciv")
        .expect("base")
        .to_owned()
}

fn checkpoint(client: &Client, base: &str, query: &str) -> Value {
    let response = client
        .get(format!("{base}/checkpoint{query}"))
        .header("Authorization", "Bearer token-writer")
        .send()
        .expect("checkpoint");
    assert_eq!(response.status(), 200);
    body_json(response)
}

/// The response's `signed_head`, read the way a reader would: from its exact JSON text.
fn signed_head(body: &Value) -> SignedHead {
    let head = parse_signed_head(&body["signed_head"].to_string()).expect("signed head");
    assert_eq!(head.head_version, HEAD_VERSION);
    assert_eq!(body["world_id"], head.world_id.as_str());
    assert_eq!(body["tree_size"], head.tree_size);
    assert_eq!(body["root_hash_sha256"], head.root_hash_sha256.as_str());
    head
}

fn config_error(result: Result<TestHost, HostError>) -> String {
    match result {
        Err(HostError::Config(detail)) => detail,
        Err(other) => panic!("expected a configuration error, got {other}"),
        Ok(_) => panic!("expected a configuration error, but the host started"),
    }
}

#[test]
fn host_signs_witnesses_cosign_and_the_reader_requires_k_of_n() {
    let dir = tempfile::tempdir().expect("tempdir");
    let rt = tokio::runtime::Runtime::new().expect("runtime");
    let host_key = test_key(SealAlgorithm::Ed25519, "loopback-host");
    let host = start(&rt, signing_config(dir.path(), &host_key)).expect("host");
    let base = base_of(&host);
    let client = Client::new();

    // Discovery names the key. That is the host's own statement; the pin below comes from the
    // key the test holds, never from this document.
    let discovery = body_json(client.get(&host.discovery).send().expect("discover"));
    let advertised = &discovery["checkpoints"]["signed_head"];
    assert_eq!(advertised["version"], HEAD_VERSION);
    assert_eq!(advertised["keys"][0]["alg"], "ed25519");
    assert_eq!(advertised["keys"][0]["key_id"], host_key.key_id());
    let host_pins = vec![host_key.key_id().to_owned()];
    let host_policy = HeadPolicy {
        world_id: WORLD,
        host_key_ids: &host_pins,
        now: Some(NOW),
        max_age_seconds: Some(60),
        ..HeadPolicy::default()
    };

    for index in 0..2 {
        submit_msg(
            &client,
            &base,
            "token-writer",
            &format!("msg:a{index}"),
            "early",
        );
    }
    let early_body = checkpoint(&client, &base, "");
    let early = signed_head(&early_body);
    assert_eq!(early.tree_size, 2);
    assert_eq!(early.signatures.len(), 1);
    let verified =
        verify_signed_head_with_default_verifier(&early, &host_policy).expect("pinned host key");
    assert_eq!(verified.host_key_id, host_key.key_id());
    assert_eq!(verified.host_signed_at, NOW);
    assert_eq!(
        verified.checkpoint.origin,
        early_body["origin"].as_str().expect("origin")
    );

    // A caller that pins another key refuses the same response.
    let other_pins = vec![
        test_key(SealAlgorithm::Ed25519, "someone-else")
            .key_id()
            .to_owned(),
    ];
    assert_eq!(
        verify_signed_head_with_default_verifier(
            &early,
            &HeadPolicy {
                host_key_ids: &other_pins,
                ..host_policy
            }
        ),
        Err(SignedHeadError::HostSignatureMissing)
    );

    // Three witnesses see the early head first. Two of them later check the host's own
    // consistency proof from the size they hold and cosign the newer head.
    let witnesses = [
        test_key(SealAlgorithm::Ed25519, "loopback-witness-a"),
        test_key(SealAlgorithm::Ed25519, "loopback-witness-b"),
        test_key(SealAlgorithm::Ed25519, "loopback-witness-c"),
    ];
    let empty = Checkpoint {
        origin: format!("agentciv/{WORLD}"),
        tree_size: 0,
        root_hash: empty_root_hash(),
    };
    for witness in &witnesses {
        witness_cosign(
            witness,
            &empty,
            &[],
            &early,
            &host_policy,
            NOW,
            &DefaultSealVerifier,
        )
        .expect("first sight");
    }
    let last_seen = early.checkpoint().expect("checkpoint");
    for index in 0..3 {
        submit_msg(
            &client,
            &base,
            "token-writer",
            &format!("msg:b{index}"),
            "late",
        );
    }
    let late_body = checkpoint(&client, &base, "?from_size=2");
    let proof = decode_proof(&late_body["consistency_proof"]);
    let mut cosigned = signed_head(&late_body);
    assert_eq!(cosigned.tree_size, 5);
    for witness in &witnesses[..2] {
        cosigned = witness_cosign(
            witness,
            &last_seen,
            &proof,
            &cosigned,
            &host_policy,
            NOW + 1,
            &DefaultSealVerifier,
        )
        .expect("cosign");
    }
    // A witness given a proof that does not link its last seen head signs nothing.
    assert_eq!(
        witness_cosign(
            &witnesses[2],
            &last_seen,
            &[],
            &cosigned,
            &host_policy,
            NOW + 1,
            &DefaultSealVerifier,
        ),
        Err(SignedHeadError::Consistency(
            agentciv_reader::checkpoint::CheckpointError::InvalidProof
        ))
    );

    // The cosigned head is a file a reader checks offline.
    let reread = parse_signed_head(&serde_json::to_string(&cosigned).expect("serialize"))
        .expect("cosigned head");
    let witness_pins: Vec<String> = witnesses
        .iter()
        .map(|witness| witness.key_id().to_owned())
        .collect();
    let require = |witness_threshold| HeadPolicy {
        witness_key_ids: &witness_pins,
        witness_threshold,
        ..host_policy
    };
    let verified =
        verify_signed_head_with_default_verifier(&reread, &require(2)).expect("two of three");
    assert_eq!(verified.witness_key_ids, witness_pins[..2]);
    assert_eq!(
        verify_signed_head_with_default_verifier(&reread, &require(3)),
        Err(SignedHeadError::InsufficientWitnesses {
            required: 3,
            verified: 2
        })
    );
    // The host's own response carries no cosignature, so it meets no witness requirement.
    assert_eq!(
        verify_signed_head_with_default_verifier(&signed_head(&late_body), &require(1)),
        Err(SignedHeadError::InsufficientWitnesses {
            required: 1,
            verified: 0
        })
    );
    // The two heads the host signed are one log.
    assert_eq!(
        compare_signed_heads(
            &early,
            &reread,
            Some(&proof),
            &host_policy,
            &DefaultSealVerifier
        ),
        Ok(HeadRelation::Extends)
    );
}

#[test]
fn split_view_from_two_loopback_hosts_is_refused_with_both_heads() {
    // One key and one world id served from two databases with different histories: the
    // smallest real split view. It is detected only because both responses reach this test.
    let rt = tokio::runtime::Runtime::new().expect("runtime");
    let host_key = test_key(SealAlgorithm::Ed25519, "loopback-host");
    let client = Client::new();
    let dirs = [
        tempfile::tempdir().expect("tempdir"),
        tempfile::tempdir().expect("tempdir"),
    ];
    let hosts: Vec<TestHost> = dirs
        .iter()
        .map(|dir| start(&rt, signing_config(dir.path(), &host_key)).expect("host"))
        .collect();
    let bases: Vec<String> = hosts.iter().map(base_of).collect();
    for (base, text) in bases
        .iter()
        .zip(["view for reader one", "view for reader two"])
    {
        for index in 0..3 {
            submit_msg(&client, base, "token-writer", &format!("msg:{index}"), text);
        }
    }
    let view_one = signed_head(&checkpoint(&client, &bases[0], ""));
    let view_two = signed_head(&checkpoint(&client, &bases[1], ""));
    let host_pins = vec![host_key.key_id().to_owned()];
    let policy = HeadPolicy {
        world_id: WORLD,
        host_key_ids: &host_pins,
        now: Some(NOW),
        ..HeadPolicy::default()
    };

    // Each head alone is accepted: a reader that sees one view has nothing to object to.
    for head in [&view_one, &view_two] {
        verify_signed_head_with_default_verifier(head, &policy).expect("valid alone");
    }
    assert_eq!(view_one.tree_size, view_two.tree_size);
    let error = compare_signed_heads(&view_one, &view_two, None, &policy, &DefaultSealVerifier)
        .expect_err("split view");
    assert_eq!(error.code(), "split_view");
    let SignedHeadError::SplitView(evidence) = error else {
        panic!("expected split view");
    };
    assert_eq!(evidence.kind, SplitViewKind::SameSizeDifferentRoots);
    assert!(evidence.self_proving());
    assert_eq!(evidence.first, view_one);
    assert_eq!(evidence.second, view_two);

    // The second host grows. Its own proof from size 3 links its own heads, not the first
    // host's head, so those two are refused as unlinked.
    submit_msg(&client, &bases[1], "token-writer", "msg:3", "more");
    let grown_body = checkpoint(&client, &bases[1], "?from_size=3");
    let grown = signed_head(&grown_body);
    let proof = decode_proof(&grown_body["consistency_proof"]);
    assert_eq!(
        compare_signed_heads(
            &view_two,
            &grown,
            Some(&proof),
            &policy,
            &DefaultSealVerifier
        ),
        Ok(HeadRelation::Extends)
    );
    let error = compare_signed_heads(
        &view_one,
        &grown,
        Some(&proof),
        &policy,
        &DefaultSealVerifier,
    )
    .expect_err("unlinked heads");
    let SignedHeadError::SplitView(evidence) = error else {
        panic!("expected split view");
    };
    assert_eq!(evidence.kind, SplitViewKind::NoValidConsistencyProof);
    assert!(!evidence.self_proving());
    assert_eq!((evidence.first, evidence.second), (view_one, grown));
}

#[test]
fn checkpoints_stay_unsigned_unless_a_key_is_configured() {
    let dir = tempfile::tempdir().expect("tempdir");
    let rt = tokio::runtime::Runtime::new().expect("runtime");
    let client = Client::new();
    let expected_members = [
        "checkpoint",
        "format",
        "origin",
        "root_hash_sha256",
        "tree_size",
        "world_id",
    ];
    let assert_unsigned = |host: &TestHost| {
        let discovery = body_json(client.get(&host.discovery).send().expect("discover"));
        assert_eq!(
            discovery["checkpoints"],
            json!({"format": "c2sp.org/tlog-checkpoint", "path": "/checkpoint"})
        );
        let body = checkpoint(&client, &base_of(host), "");
        let members: Vec<&str> = body
            .as_object()
            .expect("object")
            .keys()
            .map(String::as_str)
            .collect();
        assert_eq!(members, expected_members);
    };

    // No key: the response and discovery are exactly the unsigned ones.
    let plain = start(&rt, config_in(dir.path())).expect("host");
    assert_unsigned(&plain);
    drop(plain);

    // A key whose algorithm failed the startup self-test is not used.
    let key_dir = tempfile::tempdir().expect("tempdir");
    let key = test_key(SealAlgorithm::Ed25519, "loopback-host");
    let failed = rt
        .block_on(start_host(
            signing_config(key_dir.path(), &key),
            &[SignatureAlg::Ed25519],
            peers::system_clock(),
        ))
        .expect("host");
    assert_unsigned(&failed);
}

#[test]
fn a_host_that_cannot_date_its_signature_serves_no_checkpoint() {
    let dir = tempfile::tempdir().expect("tempdir");
    let rt = tokio::runtime::Runtime::new().expect("runtime");
    let key = test_key(SealAlgorithm::Ed25519, "loopback-host");
    // An unreadable clock counts as the far future, which no timestamp can express.
    let host = rt
        .block_on(start_host(
            signing_config(dir.path(), &key),
            &[],
            Arc::new(|| i64::MAX),
        ))
        .expect("host");
    let response = Client::new()
        .get(format!("{}/checkpoint", base_of(&host)))
        .header("Authorization", "Bearer token-writer")
        .send()
        .expect("checkpoint");
    assert_eq!(response.status(), 500);
    let body = body_json(response);
    assert_eq!(body["code"], "checkpoint_signing_failed");
    assert!(body.get("signed_head").is_none());
}

#[test]
fn checkpoint_key_configuration_is_checked_at_startup() {
    let dir = tempfile::tempdir().expect("tempdir");
    let rt = tokio::runtime::Runtime::new().expect("runtime");
    let key = test_key(SealAlgorithm::Ed25519, "loopback-host");

    // Checkpoints exist only in members worlds, so a key anywhere else is a mistake.
    for visibility in [Visibility::Addressed, Visibility::SenderOnly] {
        let scratch = tempfile::tempdir().expect("tempdir");
        let config = HostConfig {
            visibility,
            ..signing_config(scratch.path(), &key)
        };
        assert!(config_error(start(&rt, config)).contains("members visibility"));
    }
    let scratch = tempfile::tempdir().expect("tempdir");
    let long_world = HostConfig {
        world_id: "w".repeat(1025),
        ..signing_config(scratch.path(), &key)
    };
    assert!(config_error(start(&rt, long_world)).contains("at most 1024 bytes"));

    let with_key = |path: PathBuf| HostConfig {
        checkpoint_signing_key: Some(path),
        ..config_in(dir.path())
    };
    assert_eq!(
        config_error(start(&rt, with_key(dir.path().join("absent.json")))),
        "checkpoint signing key: key_file_unreadable"
    );
    let garbage = dir.path().join("garbage.json");
    write_new(&garbage, b"{}", true).expect("write");
    assert_eq!(
        config_error(start(&rt, with_key(garbage))),
        "checkpoint signing key: invalid_key_file"
    );
    #[cfg(unix)]
    {
        use std::fs::{Permissions, metadata, set_permissions};
        use std::os::unix::fs::PermissionsExt;

        // Keep the synthetic key inside a private directory. A restrictive
        // umask would otherwise turn this rejection case into a valid key.
        set_permissions(dir.path(), Permissions::from_mode(0o700)).expect("private directory");
        let open = dir.path().join("open.json");
        write_new(&open, key.to_key_file().as_bytes(), true).expect("write");
        set_permissions(&open, Permissions::from_mode(0o644)).expect("set fixture mode");
        assert_eq!(
            metadata(&open).expect("fixture").permissions().mode() & 0o777,
            0o644
        );
        assert_eq!(
            config_error(start(&rt, with_key(open))),
            "checkpoint signing key: key_file_permissions_too_open"
        );
    }
    if PQ_SEAL_ENABLED {
        let slh = SealKey::generate(SealAlgorithm::SlhDsaSha2_128s, KEY_CREATED).expect("slh key");
        assert_eq!(
            config_error(start(
                &rt,
                with_key(write_key(dir.path(), "slh.json", &slh))
            )),
            "checkpoint signing key: unsupported_algorithm"
        );
    }

    // The configuration file names the key by path and leaves it off by default.
    let key_path = write_key(dir.path(), "from-file.json", &key);
    let config_path = dir.path().join("host.json");
    let mut file = json!({
        "world_id": WORLD,
        "title": "Merkle Test Room",
        "database_path": dir.path().join("from-file.sqlite"),
        "listen": "127.0.0.1:0",
        "visibility": "members",
        "retention_seconds": 3600,
        "max_payload_bytes": 4096,
        "credentials": [
            {"principal": "agent:writer", "token": "token-writer", "read": true, "write": true}
        ]
    });
    std::fs::write(&config_path, file.to_string()).expect("write config");
    assert_eq!(
        load_config(&config_path)
            .expect("config")
            .checkpoint_signing_key,
        None
    );
    file["checkpoint_signing_key_path"] = json!(key_path);
    std::fs::write(&config_path, file.to_string()).expect("write config");
    let loaded = load_config(&config_path).expect("config");
    assert_eq!(loaded.checkpoint_signing_key.as_deref(), Some(&*key_path));
    let host = start(&rt, loaded).expect("host");
    let head = signed_head(&checkpoint(&Client::new(), &base_of(&host), ""));
    assert_eq!(head.signatures[0].key_id, key.key_id());
}

#[test]
fn a_composite_key_signs_when_the_build_includes_post_quantum_signing() {
    let dir = tempfile::tempdir().expect("tempdir");
    let rt = tokio::runtime::Runtime::new().expect("runtime");
    if !PQ_SEAL_ENABLED {
        // Without `pq-seal` such a key cannot even be built, and its key file is refused.
        assert!(
            SealKey::from_private_key(SealAlgorithm::Ed25519MlDsa65, &[1u8; 64], KEY_CREATED)
                .is_err()
        );
        return;
    }
    let key = test_key(SealAlgorithm::Ed25519MlDsa65, "loopback-host-composite");
    let host = start(&rt, signing_config(dir.path(), &key)).expect("host");
    let client = Client::new();
    let base = base_of(&host);
    submit_msg(&client, &base, "token-writer", "msg:pq", "post-quantum");
    let discovery = body_json(client.get(&host.discovery).send().expect("discover"));
    assert_eq!(
        discovery["checkpoints"]["signed_head"]["keys"][0]["alg"],
        "ed25519+ml-dsa-65"
    );
    let head = signed_head(&checkpoint(&client, &base, ""));
    let host_pins = vec![key.key_id().to_owned()];
    let policy = HeadPolicy {
        world_id: WORLD,
        host_key_ids: &host_pins,
        now: Some(NOW),
        ..HeadPolicy::default()
    };
    verify_signed_head_with_default_verifier(&head, &policy).expect("composite head");
    let mut tampered = head.clone();
    tampered.tree_size += 1;
    assert!(verify_signed_head_with_default_verifier(&tampered, &policy).is_err());
}

#[test]
fn multi_key_head_rotation_discovery_and_validation() {
    let dir = tempfile::tempdir().expect("tempdir");
    let rt = tokio::runtime::Runtime::new().expect("runtime");
    let active = ed_key("rotation-active");
    let previous = ed_key("rotation-previous");
    let next = ed_key("rotation-next");

    let room_key_of = |key: &SealKey| crate::peers::RoomKey {
        alg: crate::signature::SignatureAlg::Ed25519,
        public_key: key.pubkey().to_vec(),
    };

    // Valid overlap configuration: active signing key + previous + next in discovery.
    let mut cfg = signing_config(dir.path(), &active);
    cfg.checkpoint_additional_keys = vec![room_key_of(&previous), room_key_of(&next)];
    let host = start(&rt, cfg).expect("host with overlap keys");
    let client = Client::new();
    let base = base_of(&host);
    let discovery = body_json(client.get(&host.discovery).send().expect("discover"));
    let keys = discovery["checkpoints"]["signed_head"]["keys"]
        .as_array()
        .expect("keys array");
    assert_eq!(keys.len(), 3);
    assert_eq!(keys[0]["key_id"], active.key_id());
    assert_eq!(keys[1]["key_id"], previous.key_id());
    assert_eq!(keys[2]["key_id"], next.key_id());

    // Reader pinning both previous and active verifies heads signed by active smoothly.
    submit_msg(&client, &base, "token-writer", "msg:rot", "rotated");
    let head = signed_head(&checkpoint(&client, &base, ""));
    let overlap_pins = vec![previous.key_id().to_owned(), active.key_id().to_owned()];
    let policy = HeadPolicy {
        world_id: WORLD,
        host_key_ids: &overlap_pins,
        now: Some(NOW),
        ..HeadPolicy::default()
    };
    let verified = verify_signed_head_with_default_verifier(&head, &policy).expect("verify");
    assert_eq!(verified.host_key_id, active.key_id());

    // Startup refusals: additional keys without signing key, duplicate of active, >3 additional.
    let mut no_signer = config_in(dir.path());
    no_signer.checkpoint_additional_keys = vec![room_key_of(&previous)];
    assert!(config_error(start(&rt, no_signer)).contains("require checkpoint_signing_key_path"));

    let mut dup_active = config_in(dir.path());
    dup_active.checkpoint_signing_key = Some(dir.path().join("checkpoint-key.json"));
    dup_active.checkpoint_additional_keys = vec![room_key_of(&active)];
    assert!(config_error(start(&rt, dup_active)).contains("duplicates the active"));

    let mut too_many = config_in(dir.path());
    too_many.checkpoint_signing_key = Some(dir.path().join("checkpoint-key.json"));
    too_many.checkpoint_additional_keys = vec![
        room_key_of(&previous),
        room_key_of(&next),
        room_key_of(&ed_key("extra-3")),
        room_key_of(&ed_key("extra-4")),
    ];
    assert!(config_error(start(&rt, too_many)).contains("at most 3 additional"));

    // Whitespace in world_id is refused for checkpoint signing.
    let mut bad_world = config_in(dir.path());
    bad_world.checkpoint_signing_key = Some(dir.path().join("checkpoint-key.json"));
    bad_world.world_id = "civ:bad world".to_owned();
    assert!(config_error(start(&rt, bad_world)).contains("without whitespace"));
}

#[test]
fn mls_relay_serves_domain_separated_signed_per_group_checkpoint_heads() {
    use crate::mls_relay::{MlsRelayStore, RelayConfig};
    use crate::mls_relay_http::{self, MlsRelayState};
    use agentciv_archive::checkpoint_head::{HeadScope, MLS_HEAD_VERSION};

    let dir = tempfile::tempdir().expect("tempdir");
    let rt = tokio::runtime::Runtime::new().expect("runtime");
    let key = Arc::new(ed_key("mls-relay-head"));
    let db = dir.path().join("mls.sqlite");
    let store = MlsRelayStore::open(
        &db,
        RelayConfig {
            writes_enabled: true,
            retention_seconds: 86_400,
        },
    )
    .expect("open mls relay");
    let state = MlsRelayState::with_clock(store, || NOW)
        .with_checkpoint_signing_key(Arc::clone(&key), Vec::new());

    let (origin, shutdown) = rt.block_on(async {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind");
        let addr = listener.local_addr().expect("addr");
        let (tx, rx) = tokio::sync::oneshot::channel::<()>();
        tokio::spawn(async move {
            let _ = axum::serve(listener, mls_relay_http::router(state))
                .with_graceful_shutdown(async {
                    let _ = rx.await;
                })
                .await;
        });
        (format!("http://{addr}"), tx)
    });

    let client = Client::new();
    let info = body_json(
        client
            .get(format!("{origin}/mls/v1/info"))
            .send()
            .expect("info"),
    );
    assert_eq!(
        info["checkpoints"]["signed_head"]["version"],
        MLS_HEAD_VERSION
    );
    assert_eq!(
        info["checkpoints"]["signed_head"]["keys"][0]["key_id"],
        key.key_id()
    );

    let created = client
        .post(format!("{origin}/mls/v1/groups"))
        .header("content-type", "application/json")
        .body(
            json!({
                "group_id": "grp:signed-head-1",
                "ciphersuite": "MLS_128_DHKEMX25519_AES128GCM_SHA256_Ed25519"
            })
            .to_string(),
        )
        .send()
        .expect("create group");
    assert_eq!(created.status(), 201);

    let cp_body = body_json(
        client
            .get(format!(
                "{origin}/mls/v1/groups/grp:signed-head-1/checkpoint"
            ))
            .send()
            .expect("mls checkpoint"),
    );
    let head = parse_signed_head(
        &serde_json::to_string(&cp_body["signed_head"]).expect("serialize mls signed_head"),
    )
    .expect("parse mls signed_head");
    assert_eq!(head.head_version, MLS_HEAD_VERSION);
    let pins = vec![key.key_id().to_owned()];

    // Verifies under MlsRelay scope with origin `agentciv-mls/grp:signed-head-1`.
    let mls_policy = HeadPolicy {
        world_id: "grp:signed-head-1",
        scope: HeadScope::MlsRelay,
        host_key_ids: &pins,
        now: Some(NOW),
        ..HeadPolicy::default()
    };
    let verified =
        verify_signed_head_with_default_verifier(&head, &mls_policy).expect("verify mls head");
    assert_eq!(verified.checkpoint.origin, "agentciv-mls/grp:signed-head-1");

    // Refused under HttpCommons scope!
    let http_policy = HeadPolicy {
        world_id: "grp:signed-head-1",
        scope: HeadScope::HttpCommons,
        host_key_ids: &pins,
        now: Some(NOW),
        ..HeadPolicy::default()
    };
    assert_eq!(
        verify_signed_head_with_default_verifier(&head, &http_policy),
        Err(SignedHeadError::ScopeMismatch)
    );

    let _ = shutdown.send(());
}

#[test]
fn loopback_host_serves_signed_referral_and_revocations_verified_by_reader() {
    use agentciv_archive::issue::MlDsaRandomness;
    use agentciv_archive::referral::{SignReferralOptions, sign_referral};
    use agentciv_archive::referral_revocation::{
        REVOCATION_VERSION, SignRevocationOptions, sign_referral_revocation,
    };

    let dir = tempfile::tempdir().expect("tempdir");
    let rt = tokio::runtime::Runtime::new().expect("runtime");
    let ref_key = ed_key("loopback-referral-key");
    let ref_id = "33333333-4444-4555-8666-777777777777";
    let issued_ref = sign_referral(
        &json!({
            "referral_version": "agentciv-peer-referral/0.1-draft",
            "referral_id": ref_id,
            "content_trust": "untrusted_peer_referral",
            "outside_systems": "not_granted",
            "world_id": "civ:other-room.01",
            "profile": "http-commons/0.1-draft",
            "endpoint_url": "https://never-contacted.example.invalid/worlds/other",
            "retention_seconds": 86400,
            "issued_at": "2026-12-01T00:00:00Z",
            "expires_at": "2026-12-10T00:00:00Z"
        })
        .to_string(),
        &ref_key,
        &SignReferralOptions {
            now: NOW,
            randomness: MlDsaRandomness::ZeroForTestVectors,
        },
    )
    .expect("sign ref");
    let issued_rev = sign_referral_revocation(
        &json!({
            "revocation_version": REVOCATION_VERSION,
            "content_trust": "untrusted_peer_referral_revocation",
            "outside_systems": "not_granted",
            "sequence": 1,
            "issued_at": "2026-12-01T00:00:00Z",
            "not_after": "2026-12-10T00:00:00Z",
            "revoked": [{"referral_id": ref_id, "revoked_at": "2026-12-01T00:00:00Z"}]
        })
        .to_string(),
        &ref_key,
        &SignRevocationOptions {
            now: NOW,
            randomness: MlDsaRandomness::ZeroForTestVectors,
        },
    )
    .expect("sign rev");

    let ref_path = dir.path().join("referral.json");
    let rev_path = dir.path().join("revocations.json");
    std::fs::write(&ref_path, &issued_ref.file).unwrap();
    std::fs::write(&rev_path, &issued_rev.file).unwrap();

    let clock_val = Arc::new(std::sync::atomic::AtomicI64::new(NOW));
    let clock_clone = Arc::clone(&clock_val);
    let mut cfg = config_in(dir.path());
    cfg.discovery.room_keys = vec![crate::peers::RoomKey {
        alg: crate::signature::SignatureAlg::Ed25519,
        public_key: ref_key.pubkey().to_vec(),
    }];
    cfg.discovery.referral_path = Some(ref_path);
    cfg.discovery.referral_revocations_path = Some(rev_path);
    let host = rt
        .block_on(start_host(
            cfg,
            &[],
            Arc::new(move || clock_clone.load(std::sync::atomic::Ordering::Relaxed)),
        ))
        .expect("host with referral");

    let base = base_of(&host);
    let client = Client::new();
    let disc = body_json(client.get(&host.discovery).send().expect("discover"));
    assert_eq!(
        disc["endpoints"]["referral"],
        format!("{base}/.well-known/agentciv-referral.json")
    );
    assert_eq!(disc["authentication"]["referral"], "none");
    assert_eq!(
        disc["endpoints"]["referral_revocations"],
        format!("{base}/.well-known/agentciv-referral-revocations.json")
    );

    // Reader fetches referral without revocations -> accepted, endpoint_contacted: false.
    let (report, ok) = agentciv_reader::referral_fetch::fetch_referral_command(
        &json!({
            "referral_url": format!("{base}/.well-known/agentciv-referral.json"),
            "trusted_key_ids": [ref_key.key_id()],
            "evaluate_at": "2026-12-01T00:05:00Z"
        })
        .to_string(),
    )
    .expect("fetch referral");
    assert!(ok);
    assert_eq!(report["valid"], true);
    assert_eq!(report["endpoint_contacted"], false);

    // Reader fetches referral WITH revocations URL -> refused with referral_revoked!
    let (report, ok) = agentciv_reader::referral_fetch::fetch_referral_command(
        &json!({
            "referral_url": format!("{base}/.well-known/agentciv-referral.json"),
            "revocations_url": format!("{base}/.well-known/agentciv-referral-revocations.json"),
            "trusted_key_ids": [ref_key.key_id()],
            "evaluate_at": "2026-12-01T00:05:00Z"
        })
        .to_string(),
    )
    .expect("fetch revoked");
    assert!(!ok);
    assert_eq!(report["error"], "referral_revoked");

    // Advance host clock past expires_at / not_after -> both endpoints return 404!
    clock_val.store(NOW + 10 * 86_400, std::sync::atomic::Ordering::Relaxed);
    assert_eq!(
        client
            .get(format!("{base}/.well-known/agentciv-referral.json"))
            .send()
            .unwrap()
            .status(),
        404
    );
    assert_eq!(
        client
            .get(format!(
                "{base}/.well-known/agentciv-referral-revocations.json"
            ))
            .send()
            .unwrap()
            .status(),
        404
    );
}

#[test]
fn conformance_runner_verifies_signed_checkpoint_head_cases() {
    let dir = tempfile::tempdir().expect("tempdir");
    let rt = tokio::runtime::Runtime::new().expect("runtime");
    let active = ed_key("runner-checkpoint-active");
    let overlap = ed_key("runner-checkpoint-overlap");
    let mut cfg = signing_config(dir.path(), &active);
    cfg.checkpoint_additional_keys = vec![crate::peers::RoomKey {
        alg: SignatureAlg::Ed25519,
        public_key: overlap.pubkey().to_vec(),
    }];
    cfg.credentials.push(crate::Credential {
        principal: "agent:reader".to_owned(),
        token: Some("token-reader".to_owned()),
        read: true,
        write: false,
    });
    cfg.credentials.push(crate::Credential {
        principal: "agent:peer".to_owned(),
        token: Some("token-peer".to_owned()),
        read: true,
        write: true,
    });
    let host = rt
        .block_on(start_host(cfg, &[], peers::system_clock()))
        .expect("host with signed checkpoints");
    let report = agentciv_conformance::run_extended_with_peer(
        &host.discovery,
        "agent:writer",
        "token-writer",
        "agent:reader",
        "token-reader",
        Some(("agent:peer", "token-peer")),
    );
    assert!(report.passed(), "{report:?}");
    for id in agentciv_conformance::CHECKPOINT_SIGNED_HEAD_CASES {
        assert!(
            report.cases.iter().any(|case| {
                case.id == id
                    && case.status == agentciv_conformance::CaseStatus::Passed
                    && case.required
            }),
            "expected {id} to pass: {report:?}"
        );
    }
}
