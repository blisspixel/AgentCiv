use std::collections::BTreeMap;
use std::fs;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;

#[cfg(feature = "pq-seal")]
use agentciv_archive::checkpoint_head::HEAD_VERSION;
use agentciv_archive::checkpoint_head::{
    HeadFields, HeadRole, HeadScope, MLS_HEAD_VERSION, build_scoped_head_preimage, sign_scoped_head,
};
use agentciv_archive::issue::{MlDsaRandomness, SealKey};
use agentciv_archive::referral::{SignReferralOptions, sign_referral};
use agentciv_archive::referral_revocation::{
    REVOCATION_VERSION, SignRevocationOptions, sign_referral_revocation,
};
use agentciv_archive::seal::SealAlgorithm;
use agentciv_archive::{DefaultSealVerifier, PQ_SEAL_ENABLED};
#[cfg(feature = "pq-seal")]
use agentciv_reader::checkpoint::empty_root_hash;
use agentciv_reader::checkpoint::{
    HeadPolicy, SignedHead, SignedHeadError, encode_sha256_hex, leaf_hash, parse_signed_head,
    root_hash, sha256_bytes, verify_signed_head,
};
use serde_json::{Value, json};
use tempfile::tempdir;

const VECTORS_PATH: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../conformance/vectors/checkpoint-head-vectors.json"
);
const CREATED: &str = "2026-12-01T00:00:00Z";
const SIGNED_AT: i64 = 1_796_083_200; // 2026-12-01T00:00:00Z
const SIGNED_AT_STR: &str = "2026-12-01T00:00:00Z";
const WORLD: &str = "civ:checkpoint-vectors.01";
const MLS_GROUP: &str = "grp:checkpoint-vectors.01";

fn test_key(alg: SealAlgorithm, label: &str) -> SealKey {
    let seed = sha256_bytes(label.as_bytes());
    let private = match alg {
        SealAlgorithm::Ed25519MlDsa65 => [seed, seed].concat(),
        _ => seed.to_vec(),
    };
    SealKey::from_private_key(alg, &private, CREATED).expect("test key")
}

fn leaves(count: usize) -> Vec<[u8; 32]> {
    (1..=count)
        .map(|seq| {
            let raw = format!(r#"{{"id":"m:{seq}"}}"#);
            leaf_hash(
                &format!("event:{seq}"),
                seq as u64,
                CREATED,
                &sha256_bytes(raw.as_bytes()),
            )
        })
        .collect()
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(feature = "pq-seal")]
fn build_vectors_document() -> String {
    let host_ed = test_key(SealAlgorithm::Ed25519, "vec-head-host-ed");
    let host_mldsa = test_key(SealAlgorithm::MlDsa65, "vec-head-host-mldsa");
    let host_comp = test_key(SealAlgorithm::Ed25519MlDsa65, "vec-head-host-comp");
    let witness_a = test_key(SealAlgorithm::Ed25519, "vec-head-witness-a");
    let witness_b = test_key(SealAlgorithm::Ed25519, "vec-head-witness-b");
    let stranger = test_key(SealAlgorithm::Ed25519, "vec-head-stranger");

    let l3 = leaves(3);
    let r3 = root_hash(&l3);
    let r3_hex = encode_sha256_hex(&r3);
    let empty_root = empty_root_hash();
    let empty_hex = encode_sha256_hex(&empty_root);

    let make_head = |scope: HeadScope,
                     world_id: &str,
                     tree_size: u64,
                     root: &[u8; 32],
                     signers: &[(&SealKey, HeadRole, i64)]|
     -> SignedHead {
        let fields = HeadFields {
            world_id,
            tree_size,
            root_hash: root,
        };
        let signatures = signers
            .iter()
            .map(|(k, role, ts)| {
                sign_scoped_head(
                    scope,
                    k,
                    &fields,
                    *role,
                    *ts,
                    MlDsaRandomness::ZeroForTestVectors,
                )
                .expect("sign")
            })
            .collect();
        SignedHead {
            head_version: scope.version().to_owned(),
            world_id: world_id.to_owned(),
            tree_size,
            root_hash_sha256: encode_sha256_hex(root),
            signatures,
        }
    };

    let ed_head = make_head(
        HeadScope::HttpCommons,
        WORLD,
        3,
        &r3,
        &[(&host_ed, HeadRole::Host, SIGNED_AT)],
    );
    let ed_preimage = build_scoped_head_preimage(
        HeadScope::HttpCommons,
        &HeadFields {
            world_id: WORLD,
            tree_size: 3,
            root_hash: &r3,
        },
        HeadRole::Host,
        SIGNED_AT_STR,
        SealAlgorithm::Ed25519,
        host_ed.key_id(),
    );

    let mldsa_head = make_head(
        HeadScope::HttpCommons,
        WORLD,
        3,
        &r3,
        &[(&host_mldsa, HeadRole::Host, SIGNED_AT)],
    );
    let comp_head = make_head(
        HeadScope::HttpCommons,
        WORLD,
        3,
        &r3,
        &[(&host_comp, HeadRole::Host, SIGNED_AT)],
    );
    let witness_head = make_head(
        HeadScope::HttpCommons,
        WORLD,
        3,
        &r3,
        &[
            (&host_ed, HeadRole::Host, SIGNED_AT),
            (&witness_a, HeadRole::Witness, SIGNED_AT + 5),
            (&witness_b, HeadRole::Witness, SIGNED_AT + 10),
        ],
    );
    let empty_head = make_head(
        HeadScope::HttpCommons,
        WORLD,
        0,
        &empty_root,
        &[(&host_ed, HeadRole::Host, SIGNED_AT)],
    );
    let mls_head = make_head(
        HeadScope::MlsRelay,
        MLS_GROUP,
        3,
        &r3,
        &[(&host_ed, HeadRole::Host, SIGNED_AT)],
    );
    let mls_preimage = build_scoped_head_preimage(
        HeadScope::MlsRelay,
        &HeadFields {
            world_id: MLS_GROUP,
            tree_size: 3,
            root_hash: &r3,
        },
        HeadRole::Host,
        SIGNED_AT_STR,
        SealAlgorithm::Ed25519,
        host_ed.key_id(),
    );

    // Negative heads.
    let mut tampered_root = ed_head.clone();
    tampered_root.root_hash_sha256 = "0".repeat(64);

    let mut role_swapped = ed_head.clone();
    role_swapped.signatures[0].role = HeadRole::Witness;

    let mut cross_scope_relabeled = mls_head.clone();
    cross_scope_relabeled.head_version = HEAD_VERSION.to_owned();

    let forged_empty_root = make_head(
        HeadScope::HttpCommons,
        WORLD,
        0,
        &r3,
        &[(&host_ed, HeadRole::Host, SIGNED_AT)],
    );

    let mut duplicate_signer = ed_head.clone();
    duplicate_signer
        .signatures
        .push(ed_head.signatures[0].clone());

    let cases = vec![
        json!({
            "id": "valid-ed25519-http-commons",
            "description": "Ed25519 host-signed HTTP Commons head with exact preimage bytes",
            "requires_feature": null,
            "head": ed_head,
            "policy": {
                "world_id": WORLD,
                "scope": "http_commons",
                "host_key_ids": [host_ed.key_id()],
                "witness_key_ids": [],
                "witness_threshold": 0,
                "now": SIGNED_AT,
                "max_age_seconds": 300
            },
            "expected": {
                "valid": true,
                "origin": format!("agentciv/{WORLD}"),
                "preimage_hex": hex(&ed_preimage),
                "preimage_sha256": encode_sha256_hex(&sha256_bytes(&ed_preimage))
            }
        }),
        json!({
            "id": "valid-ml-dsa-65-http-commons",
            "description": "ML-DSA-65 host-signed HTTP Commons head",
            "requires_feature": "pq-seal",
            "head": mldsa_head,
            "policy": {
                "world_id": WORLD,
                "scope": "http_commons",
                "host_key_ids": [host_mldsa.key_id()],
                "witness_key_ids": [],
                "witness_threshold": 0,
                "now": SIGNED_AT,
                "max_age_seconds": 300
            },
            "expected": {
                "valid": true,
                "origin": format!("agentciv/{WORLD}")
            }
        }),
        json!({
            "id": "valid-composite-http-commons",
            "description": "RFC 10073 ed25519+ml-dsa-65 composite host-signed HTTP Commons head",
            "requires_feature": "pq-seal",
            "head": comp_head,
            "policy": {
                "world_id": WORLD,
                "scope": "http_commons",
                "host_key_ids": [host_comp.key_id()],
                "witness_key_ids": [],
                "witness_threshold": 0,
                "now": SIGNED_AT,
                "max_age_seconds": 300
            },
            "expected": {
                "valid": true,
                "origin": format!("agentciv/{WORLD}")
            }
        }),
        json!({
            "id": "valid-2-of-2-witnesses",
            "description": "Host signature plus two pinned witness cosignatures",
            "requires_feature": null,
            "head": witness_head,
            "policy": {
                "world_id": WORLD,
                "scope": "http_commons",
                "host_key_ids": [host_ed.key_id()],
                "witness_key_ids": [witness_a.key_id(), witness_b.key_id()],
                "witness_threshold": 2,
                "now": SIGNED_AT + 15,
                "max_age_seconds": 300
            },
            "expected": {
                "valid": true,
                "origin": format!("agentciv/{WORLD}")
            }
        }),
        json!({
            "id": "valid-empty-tree",
            "description": "Empty tree (tree_size 0) with exact RFC 9162 SHA-256(\"\") root",
            "requires_feature": null,
            "head": empty_head,
            "policy": {
                "world_id": WORLD,
                "scope": "http_commons",
                "host_key_ids": [host_ed.key_id()],
                "witness_key_ids": [],
                "witness_threshold": 0,
                "now": SIGNED_AT,
                "max_age_seconds": 300
            },
            "expected": {
                "valid": true,
                "origin": format!("agentciv/{WORLD}"),
                "root_hash_sha256": empty_hex
            }
        }),
        json!({
            "id": "valid-mls-relay-scoped",
            "description": "MLS relay per-group signed head with distinct domain separator",
            "requires_feature": null,
            "head": mls_head,
            "policy": {
                "world_id": MLS_GROUP,
                "scope": "mls_relay",
                "host_key_ids": [host_ed.key_id()],
                "witness_key_ids": [],
                "witness_threshold": 0,
                "now": SIGNED_AT,
                "max_age_seconds": 300
            },
            "expected": {
                "valid": true,
                "origin": format!("agentciv-mls/{MLS_GROUP}"),
                "preimage_hex": hex(&mls_preimage),
                "preimage_sha256": encode_sha256_hex(&sha256_bytes(&mls_preimage))
            }
        }),
        json!({
            "id": "reject-tampered-root",
            "description": "Root hash modified after signing fails cryptographic verification",
            "requires_feature": null,
            "head": tampered_root,
            "policy": {
                "world_id": WORLD,
                "scope": "http_commons",
                "host_key_ids": [host_ed.key_id()],
                "witness_key_ids": [],
                "witness_threshold": 0,
                "now": SIGNED_AT,
                "max_age_seconds": 300
            },
            "expected": {
                "valid": false,
                "error": "cryptographic_verification_failed"
            }
        }),
        json!({
            "id": "reject-role-swap",
            "description": "Host signature relabeled as witness fails cryptographic verification",
            "requires_feature": null,
            "head": role_swapped,
            "policy": {
                "world_id": WORLD,
                "scope": "http_commons",
                "host_key_ids": [host_ed.key_id()],
                "witness_key_ids": [witness_a.key_id()],
                "witness_threshold": 0,
                "now": SIGNED_AT,
                "max_age_seconds": 300
            },
            "expected": {
                "valid": false,
                "error": "host_signature_missing"
            }
        }),
        json!({
            "id": "reject-scope-mismatch",
            "description": "MLS relay head checked under HTTP Commons policy is refused with scope_mismatch",
            "requires_feature": null,
            "head": mls_head,
            "policy": {
                "world_id": MLS_GROUP,
                "scope": "http_commons",
                "host_key_ids": [host_ed.key_id()],
                "witness_key_ids": [],
                "witness_threshold": 0,
                "now": SIGNED_AT,
                "max_age_seconds": 300
            },
            "expected": {
                "valid": false,
                "error": "scope_mismatch"
            }
        }),
        json!({
            "id": "reject-cross-scope-relabeled-signature",
            "description": "MLS signature copied into HTTP Commons head fails domain-separated preimage verification",
            "requires_feature": null,
            "head": cross_scope_relabeled,
            "policy": {
                "world_id": MLS_GROUP,
                "scope": "http_commons",
                "host_key_ids": [host_ed.key_id()],
                "witness_key_ids": [],
                "witness_threshold": 0,
                "now": SIGNED_AT,
                "max_age_seconds": 300
            },
            "expected": {
                "valid": false,
                "error": "cryptographic_verification_failed"
            }
        }),
        json!({
            "id": "reject-empty-tree-non-empty-root",
            "description": "tree_size 0 with non-empty root hash is refused structurally",
            "requires_feature": null,
            "head": forged_empty_root,
            "policy": {
                "world_id": WORLD,
                "scope": "http_commons",
                "host_key_ids": [host_ed.key_id()],
                "witness_key_ids": [],
                "witness_threshold": 0,
                "now": SIGNED_AT,
                "max_age_seconds": 300
            },
            "expected": {
                "valid": false,
                "error": "invalid_signed_head"
            }
        }),
        json!({
            "id": "reject-unpinned-host-key",
            "description": "Valid signature from an unpinned host key is refused",
            "requires_feature": null,
            "head": ed_head,
            "policy": {
                "world_id": WORLD,
                "scope": "http_commons",
                "host_key_ids": [stranger.key_id()],
                "witness_key_ids": [],
                "witness_threshold": 0,
                "now": SIGNED_AT,
                "max_age_seconds": 300
            },
            "expected": {
                "valid": false,
                "error": "host_signature_missing"
            }
        }),
        json!({
            "id": "reject-insufficient-witnesses",
            "description": "Host head with 0 witnesses fails threshold 1",
            "requires_feature": null,
            "head": ed_head,
            "policy": {
                "world_id": WORLD,
                "scope": "http_commons",
                "host_key_ids": [host_ed.key_id()],
                "witness_key_ids": [witness_a.key_id()],
                "witness_threshold": 1,
                "now": SIGNED_AT,
                "max_age_seconds": 300
            },
            "expected": {
                "valid": false,
                "error": "insufficient_witnesses"
            }
        }),
        json!({
            "id": "reject-duplicate-signer",
            "description": "Repeated key_id in signatures is refused",
            "requires_feature": null,
            "head": duplicate_signer,
            "policy": {
                "world_id": WORLD,
                "scope": "http_commons",
                "host_key_ids": [host_ed.key_id()],
                "witness_key_ids": [],
                "witness_threshold": 0,
                "now": SIGNED_AT,
                "max_age_seconds": 300
            },
            "expected": {
                "valid": false,
                "error": "duplicate_signer"
            }
        }),
        json!({
            "id": "reject-stale-head",
            "description": "Host signature older than max_age_seconds is refused",
            "requires_feature": null,
            "head": ed_head,
            "policy": {
                "world_id": WORLD,
                "scope": "http_commons",
                "host_key_ids": [host_ed.key_id()],
                "witness_key_ids": [],
                "witness_threshold": 0,
                "now": SIGNED_AT + 600,
                "max_age_seconds": 300
            },
            "expected": {
                "valid": false,
                "error": "stale_head"
            }
        }),
        json!({
            "id": "reject-future-head",
            "description": "Host signature more than 300s ahead of caller clock is refused",
            "requires_feature": null,
            "head": ed_head,
            "policy": {
                "world_id": WORLD,
                "scope": "http_commons",
                "host_key_ids": [host_ed.key_id()],
                "witness_key_ids": [],
                "witness_threshold": 0,
                "now": SIGNED_AT - 301,
                "max_age_seconds": 300
            },
            "expected": {
                "valid": false,
                "error": "signed_in_future"
            }
        }),
        json!({
            "id": "reject-wrong-world",
            "description": "Head signed for one world fails policy expecting another",
            "requires_feature": null,
            "head": ed_head,
            "policy": {
                "world_id": "civ:other-world.01",
                "scope": "http_commons",
                "host_key_ids": [host_ed.key_id()],
                "witness_key_ids": [],
                "witness_threshold": 0,
                "now": SIGNED_AT,
                "max_age_seconds": 300
            },
            "expected": {
                "valid": false,
                "error": "world_mismatch"
            }
        }),
    ];

    let doc = json!({
        "vector_version": "agentciv-checkpoint-head-vectors/0.1",
        "note": "Deterministic test-only keys derived from fixed public labels; never real room or witness keys.",
        "root_hash_size_3": r3_hex,
        "cases": cases
    });
    let mut text = serde_json::to_string_pretty(&doc).expect("serialize vectors");
    text.push('\n');
    text
}

#[test]
fn recorded_checkpoint_head_vectors_match_and_verify() {
    #[cfg(feature = "pq-seal")]
    {
        let regenerated = build_vectors_document();
        if std::env::var("AGENTCIV_WRITE_VECTORS").as_deref() == Ok("1") {
            fs::write(VECTORS_PATH, &regenerated).expect("write checkpoint vectors");
        } else {
            let existing = fs::read_to_string(VECTORS_PATH).expect("read checkpoint vectors");
            assert_eq!(
                existing, regenerated,
                "checkpoint-head-vectors.json drifted"
            );
        }
    }

    let raw = fs::read_to_string(VECTORS_PATH).expect("read checkpoint vectors");
    let doc: Value = serde_json::from_str(&raw).expect("parse vectors");
    let cases = doc["cases"].as_array().expect("cases array");
    assert!(cases.len() >= 17);

    for case in cases {
        let id = case["id"].as_str().unwrap();
        let head_str = serde_json::to_string(&case["head"]).unwrap();
        let pol = &case["policy"];
        let scope: HeadScope = serde_json::from_value(pol["scope"].clone()).unwrap();
        let host_ids: Vec<String> = pol["host_key_ids"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap().to_owned())
            .collect();
        let witness_ids: Vec<String> = pol["witness_key_ids"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap().to_owned())
            .collect();
        let policy = HeadPolicy {
            world_id: pol["world_id"].as_str().unwrap(),
            scope,
            host_key_ids: &host_ids,
            witness_key_ids: &witness_ids,
            witness_threshold: pol["witness_threshold"].as_u64().unwrap() as usize,
            now: pol["now"].as_i64(),
            max_age_seconds: pol["max_age_seconds"].as_i64(),
        };
        let result = parse_signed_head(&head_str)
            .and_then(|head| verify_signed_head(&head, &policy, &DefaultSealVerifier));
        let expected = &case["expected"];
        if !case["requires_feature"].is_null() && !PQ_SEAL_ENABLED {
            assert_eq!(
                result.unwrap_err().code(),
                "unsupported_algorithm",
                "case {id}"
            );
        } else if expected["valid"] == true {
            let verified = result.unwrap_or_else(|e| panic!("case {id} failed: {e}"));
            assert_eq!(
                verified.checkpoint.origin,
                expected["origin"].as_str().unwrap(),
                "case {id}"
            );
            if let Some(preimage_hex) = expected["preimage_hex"].as_str() {
                let head: SignedHead = serde_json::from_value(case["head"].clone()).unwrap();
                let sig = &head.signatures[0];
                let root = verified.checkpoint.root_hash;
                let rebuilt = build_scoped_head_preimage(
                    scope,
                    &HeadFields {
                        world_id: &head.world_id,
                        tree_size: head.tree_size,
                        root_hash: &root,
                    },
                    sig.role,
                    &sig.signed_at,
                    sig.alg,
                    &sig.key_id,
                );
                assert_eq!(hex(&rebuilt), preimage_hex, "case {id} preimage");
                assert_eq!(
                    encode_sha256_hex(&sha256_bytes(&rebuilt)),
                    expected["preimage_sha256"].as_str().unwrap(),
                    "case {id} preimage sha256"
                );
            }
        } else {
            let err = result.expect_err(&format!("case {id} must fail"));
            assert_eq!(err.code(), expected["error"].as_str().unwrap(), "case {id}");
        }
    }
}

fn reader_bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_agentciv-reader"))
}

struct LoopbackServer {
    origin: String,
    stop: Arc<AtomicBool>,
    handle: Option<thread::JoinHandle<()>>,
}

impl LoopbackServer {
    fn start(routes: BTreeMap<String, (u16, String)>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
        let addr = listener.local_addr().expect("addr");
        listener.set_nonblocking(true).expect("nonblocking");
        let stop = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&stop);
        let handle = thread::spawn(move || {
            while !flag.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        let _ = stream.set_nonblocking(false);
                        let mut buf = [0u8; 4096];
                        if let Ok(n) = stream.read(&mut buf) {
                            let req = String::from_utf8_lossy(&buf[..n]);
                            let target = req
                                .lines()
                                .next()
                                .and_then(|line| line.split_whitespace().nth(1))
                                .unwrap_or("/");
                            let (status, body) = routes
                                .get(target)
                                .cloned()
                                .unwrap_or((404, r#"{"error":"not_found"}"#.to_owned()));
                            let resp = format!(
                                "HTTP/1.1 {status} OK\r\nContent-Type: application/json\r\nCache-Control: no-store\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                                body.len()
                            );
                            let _ = stream.write_all(resp.as_bytes());
                            let _ = stream.flush();
                        }
                    }
                    Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(std::time::Duration::from_millis(5));
                    }
                    Err(_) => break,
                }
            }
        });
        Self {
            origin: format!("http://{addr}"),
            stop,
            handle: Some(handle),
        }
    }
}

impl Drop for LoopbackServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

#[test]
fn reader_cli_checkpoint_and_referral_commands_work_end_to_end() {
    let dir = tempdir().expect("tempdir");
    let host_key = test_key(SealAlgorithm::Ed25519, "cli-head-host");
    let l1 = leaves(1);
    let r1 = root_hash(&l1);
    let l2 = leaves(2);
    let r2 = root_hash(&l2);
    let r1_fork = sha256_bytes(b"forked-leaf");

    let sign_one = |scope: HeadScope, wid: &str, size: u64, root: &[u8; 32]| -> SignedHead {
        let fields = HeadFields {
            world_id: wid,
            tree_size: size,
            root_hash: root,
        };
        let sig = sign_scoped_head(
            scope,
            &host_key,
            &fields,
            HeadRole::Host,
            SIGNED_AT,
            MlDsaRandomness::ZeroForTestVectors,
        )
        .expect("sign");
        SignedHead {
            head_version: scope.version().to_owned(),
            world_id: wid.to_owned(),
            tree_size: size,
            root_hash_sha256: encode_sha256_hex(root),
            signatures: vec![sig],
        }
    };

    let head1 = sign_one(HeadScope::HttpCommons, WORLD, 1, &r1);
    let head2 = sign_one(HeadScope::HttpCommons, WORLD, 2, &r2);
    let head1_fork = sign_one(HeadScope::HttpCommons, WORLD, 1, &r1_fork);
    let mls_head1 = sign_one(HeadScope::MlsRelay, MLS_GROUP, 1, &r1);

    let head1_path = dir.path().join("head1.json");
    let head2_path = dir.path().join("head2.json");
    let fork_path = dir.path().join("head1-fork.json");
    let policy_path = dir.path().join("policy.json");
    let proof_path = dir.path().join("proof.json");
    fs::write(&head1_path, serde_json::to_string_pretty(&head1).unwrap()).unwrap();
    fs::write(&head2_path, serde_json::to_string_pretty(&head2).unwrap()).unwrap();
    fs::write(
        &fork_path,
        serde_json::to_string_pretty(&head1_fork).unwrap(),
    )
    .unwrap();
    fs::write(
        &policy_path,
        serde_json::to_string_pretty(&json!({
            "world_id": WORLD,
            "host_key_ids": [host_key.key_id()],
            "now": SIGNED_AT_STR,
            "max_age_seconds": 300
        }))
        .unwrap(),
    )
    .unwrap();
    // Consistency proof from size 1 to size 2 is simply [leaf_1] = [l2[1]].
    fs::write(
        &proof_path,
        serde_json::to_string(&json!([encode_sha256_hex(&l2[1])])).unwrap(),
    )
    .unwrap();

    // 1. verify-checkpoint-head succeeds.
    let out = Command::new(reader_bin())
        .args([
            "verify-checkpoint-head",
            head1_path.to_str().unwrap(),
            policy_path.to_str().unwrap(),
        ])
        .output()
        .expect("run verify-checkpoint-head");
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let report: Value = serde_json::from_slice(&out.stdout).expect("json");
    assert_eq!(report["valid"], true);
    assert_eq!(report["split_view_impossible"], false);

    // 2. compare-checkpoint-heads extends with valid proof.
    let out = Command::new(reader_bin())
        .args([
            "compare-checkpoint-heads",
            head1_path.to_str().unwrap(),
            head2_path.to_str().unwrap(),
            policy_path.to_str().unwrap(),
            proof_path.to_str().unwrap(),
        ])
        .output()
        .expect("run compare");
    assert!(out.status.success());
    let report: Value = serde_json::from_slice(&out.stdout).expect("json");
    assert_eq!(report["relation"], "extends");
    assert_eq!(report["split_view_detected"], false);

    // 3. compare-checkpoint-heads refuses split_view with both heads reported.
    let out = Command::new(reader_bin())
        .args([
            "compare-checkpoint-heads",
            head1_path.to_str().unwrap(),
            fork_path.to_str().unwrap(),
            policy_path.to_str().unwrap(),
        ])
        .output()
        .expect("run split_view compare");
    assert!(!out.status.success());
    let report: Value = serde_json::from_slice(&out.stdout).expect("json");
    assert_eq!(report["code"], "split_view");
    assert_eq!(report["split_view_detected"], true);
    assert_eq!(report["self_proving"], true);
    assert_eq!(
        report["evidence"]["first"]["root_hash_sha256"],
        head1.root_hash_sha256
    );
    assert_eq!(
        report["evidence"]["second"]["root_hash_sha256"],
        head1_fork.root_hash_sha256
    );

    // 4. Loopback fetch-checkpoint (HTTP Commons + MLS Relay) and fetch-referral (valid, replay, revoked).
    let ref_key = test_key(SealAlgorithm::Ed25519, "cli-ref-signer");
    let ref_id = "22222222-3333-4444-8555-666666666666";
    let ref_draft = json!({
        "referral_version": "agentciv-peer-referral/0.1-draft",
        "referral_id": ref_id,
        "content_trust": "untrusted_peer_referral",
        "outside_systems": "not_granted",
        "world_id": "civ:referred-room.01",
        "profile": "http-commons/0.1-draft",
        "endpoint_url": "https://never-contacted.example.invalid/worlds/referred",
        "retention_seconds": 86400,
        "issued_at": "2026-12-01T00:00:00Z",
        "expires_at": "2026-12-10T00:00:00Z",
        "audience": "civ:local-reader"
    })
    .to_string();
    let signed_ref = sign_referral(
        &ref_draft,
        &ref_key,
        &SignReferralOptions {
            now: SIGNED_AT + 60,
            randomness: MlDsaRandomness::ZeroForTestVectors,
        },
    )
    .expect("sign referral");

    let rev_draft = json!({
        "revocation_version": REVOCATION_VERSION,
        "content_trust": "untrusted_peer_referral_revocation",
        "outside_systems": "not_granted",
        "sequence": 1,
        "issued_at": "2026-12-01T00:00:00Z",
        "not_after": "2026-12-15T00:00:00Z",
        "revoked": [{"referral_id": ref_id, "revoked_at": "2026-12-01T00:01:00Z"}]
    })
    .to_string();
    let signed_rev = sign_referral_revocation(
        &rev_draft,
        &ref_key,
        &SignRevocationOptions {
            now: SIGNED_AT + 60,
            randomness: MlDsaRandomness::ZeroForTestVectors,
        },
    )
    .expect("sign rev");

    let mut routes = BTreeMap::new();
    routes.insert(
        "/checkpoint?from_size=1".to_owned(),
        (
            200,
            json!({
                "format": "c2sp.org/tlog-checkpoint",
                "world_id": WORLD,
                "origin": format!("agentciv/{WORLD}"),
                "tree_size": 2,
                "root_hash_sha256": head2.root_hash_sha256,
                "consistency_proof": [encode_sha256_hex(&l2[1])],
                "signed_head": head2
            })
            .to_string(),
        ),
    );
    routes.insert(
        format!("/mls/v1/groups/{MLS_GROUP}/checkpoint"),
        (
            200,
            json!({
                "group_id": MLS_GROUP,
                "origin": format!("agentciv-mls/{MLS_GROUP}"),
                "tree_size": 1,
                "root_hash_hex": mls_head1.root_hash_sha256,
                "signed_head": mls_head1
            })
            .to_string(),
        ),
    );
    routes.insert(
        "/.well-known/agentciv-referral.json".to_owned(),
        (200, signed_ref.file.clone()),
    );
    routes.insert(
        "/.well-known/agentciv-referral-revocations.json".to_owned(),
        (200, signed_rev.file.clone()),
    );
    let server = LoopbackServer::start(routes);

    // fetch-checkpoint (HTTP Commons with previous head)
    let fetch_cp_cfg = dir.path().join("fetch-cp.json");
    fs::write(
        &fetch_cp_cfg,
        serde_json::to_string_pretty(&json!({
            "origin": server.origin,
            "world_id": WORLD,
            "token": "demo-token",
            "host_key_ids": [host_key.key_id()],
            "now": SIGNED_AT_STR,
            "max_age_seconds": 300
        }))
        .unwrap(),
    )
    .unwrap();
    let out = Command::new(reader_bin())
        .args([
            "fetch-checkpoint",
            fetch_cp_cfg.to_str().unwrap(),
            head1_path.to_str().unwrap(),
        ])
        .output()
        .expect("fetch-checkpoint http");
    assert!(
        out.status.success(),
        "out: {}",
        String::from_utf8_lossy(&out.stdout)
    );
    let report: Value = serde_json::from_slice(&out.stdout).expect("json");
    assert_eq!(report["valid"], true);
    assert_eq!(report["relation_to_previous"], "extends");

    // fetch-checkpoint (MLS Relay)
    let fetch_mls_cfg = dir.path().join("fetch-mls-cp.json");
    fs::write(
        &fetch_mls_cfg,
        serde_json::to_string_pretty(&json!({
            "origin": server.origin,
            "world_id": MLS_GROUP,
            "scope": "mls_relay",
            "host_key_ids": [host_key.key_id()],
            "now": SIGNED_AT_STR,
            "max_age_seconds": 300
        }))
        .unwrap(),
    )
    .unwrap();
    let out = Command::new(reader_bin())
        .args(["fetch-checkpoint", fetch_mls_cfg.to_str().unwrap()])
        .output()
        .expect("fetch-checkpoint mls");
    assert!(out.status.success());
    let report: Value = serde_json::from_slice(&out.stdout).expect("json");
    assert_eq!(report["valid"], true);
    assert_eq!(report["scope"], "mls_relay");
    assert_eq!(report["origin"], format!("agentciv-mls/{MLS_GROUP}"));

    // fetch-referral (accepted once, seen ledger persisted atomically, replayed refused)
    let ledger_path = dir.path().join("seen.json");
    let fetch_ref_cfg = dir.path().join("fetch-ref.json");
    fs::write(
        &fetch_ref_cfg,
        serde_json::to_string_pretty(&json!({
            "referral_url": format!("{}/.well-known/agentciv-referral.json", server.origin),
            "trusted_key_ids": [ref_key.key_id()],
            "audiences": ["civ:local-reader"],
            "require_audience": true,
            "seen_ledger_path": ledger_path,
            "evaluate_at": "2026-12-01T00:05:00Z"
        }))
        .unwrap(),
    )
    .unwrap();
    let out = Command::new(reader_bin())
        .args(["fetch-referral", fetch_ref_cfg.to_str().unwrap()])
        .output()
        .expect("fetch-referral first");
    assert!(
        out.status.success(),
        "out: {}",
        String::from_utf8_lossy(&out.stdout)
    );
    let report: Value = serde_json::from_slice(&out.stdout).expect("json");
    assert_eq!(report["valid"], true);
    assert_eq!(report["endpoint_contacted"], false);
    assert_eq!(report["seen_ledger_updated"], true);
    assert_eq!(report["referral_is_endorsement"], false);

    // Second fetch replays against seen ledger -> referral_replayed!
    let out = Command::new(reader_bin())
        .args(["fetch-referral", fetch_ref_cfg.to_str().unwrap()])
        .output()
        .expect("fetch-referral replay");
    assert!(!out.status.success());
    let report: Value = serde_json::from_slice(&out.stdout).expect("json");
    assert_eq!(report["error"], "referral_replayed");

    // Fetch with revocation URL -> referral_revoked (even without seen ledger)!
    let fetch_rev_cfg = dir.path().join("fetch-ref-revoked.json");
    fs::write(
        &fetch_rev_cfg,
        serde_json::to_string_pretty(&json!({
            "referral_url": format!("{}/.well-known/agentciv-referral.json", server.origin),
            "revocations_url": format!("{}/.well-known/agentciv-referral-revocations.json", server.origin),
            "trusted_key_ids": [ref_key.key_id()],
            "audiences": ["civ:local-reader"],
            "evaluate_at": "2026-12-01T00:05:00Z"
        }))
        .unwrap(),
    )
    .unwrap();
    let out = Command::new(reader_bin())
        .args(["fetch-referral", fetch_rev_cfg.to_str().unwrap()])
        .output()
        .expect("fetch-referral revoked");
    assert!(!out.status.success());
    let report: Value = serde_json::from_slice(&out.stdout).expect("json");
    assert_eq!(report["error"], "referral_revoked");
    assert_eq!(report["endpoint_contacted"], false);

    // Non-loopback URL is refused before any network call.
    let remote_cfg = dir.path().join("fetch-ref-remote.json");
    fs::write(
        &remote_cfg,
        serde_json::to_string_pretty(&json!({
            "referral_url": "https://example.org/.well-known/agentciv-referral.json",
            "trusted_key_ids": [ref_key.key_id()],
            "evaluate_at": "2026-12-01T00:05:00Z"
        }))
        .unwrap(),
    )
    .unwrap();
    let out = Command::new(reader_bin())
        .args(["fetch-referral", remote_cfg.to_str().unwrap()])
        .output()
        .expect("fetch-referral remote");
    assert!(!out.status.success());
    let err: Value = serde_json::from_slice(&out.stderr).expect("stderr json");
    assert_eq!(err["code"], "invalid_origin");

    // Guard check: SignedHeadError::ScopeMismatch code stays stable.
    assert_eq!(SignedHeadError::ScopeMismatch.code(), "scope_mismatch");
    assert_eq!(MLS_HEAD_VERSION, "agentciv-mls-checkpoint-head/0.1-draft");
}

#[test]
fn fetch_checkpoint_refuses_rollback_headers_and_reflection_and_allows_stale_previous() {
    let dir = tempdir().expect("tempdir");
    let host_key = test_key(SealAlgorithm::Ed25519, "cli-head-rollback-host");
    let l1 = leaves(1);
    let r1 = root_hash(&l1);
    let l2 = leaves(2);
    let r2 = root_hash(&l2);
    let r0 = agentciv_reader::checkpoint::empty_root_hash();

    let sign_at = |size: u64, root: &[u8; 32], ts: i64| -> SignedHead {
        let fields = HeadFields {
            world_id: WORLD,
            tree_size: size,
            root_hash: root,
        };
        let sig = sign_scoped_head(
            HeadScope::HttpCommons,
            &host_key,
            &fields,
            HeadRole::Host,
            ts,
            MlDsaRandomness::ZeroForTestVectors,
        )
        .expect("sign");
        SignedHead {
            head_version: HeadScope::HttpCommons.version().to_owned(),
            world_id: WORLD.to_owned(),
            tree_size: size,
            root_hash_sha256: encode_sha256_hex(root),
            signatures: vec![sig],
        }
    };

    let head0 = sign_at(0, &r0, SIGNED_AT);
    let head1_stale = sign_at(1, &r1, SIGNED_AT - 10_000);
    let head1_fresh = sign_at(1, &r1, SIGNED_AT);
    let head2 = sign_at(2, &r2, SIGNED_AT);

    let head1_stale_path = dir.path().join("head1-stale.json");
    let head2_path = dir.path().join("head2.json");
    fs::write(
        &head1_stale_path,
        serde_json::to_string_pretty(&head1_stale).unwrap(),
    )
    .unwrap();
    fs::write(&head2_path, serde_json::to_string_pretty(&head2).unwrap()).unwrap();

    // 1. Server rolls back from tree_size 2 -> 1 (even with a valid proof from 1 -> 2!).
    let mut routes = BTreeMap::new();
    routes.insert(
        "/checkpoint?from_size=2".to_owned(),
        (
            200,
            json!({
                "format": "c2sp.org/tlog-checkpoint",
                "world_id": WORLD,
                "origin": format!("agentciv/{WORLD}"),
                "tree_size": 1,
                "root_hash_sha256": head1_fresh.root_hash_sha256,
                "consistency_proof": [encode_sha256_hex(&l2[1])],
                "signed_head": head1_fresh
            })
            .to_string(),
        ),
    );
    // Also serve a valid extension from stale head1 -> fresh head2.
    routes.insert(
        "/checkpoint?from_size=1".to_owned(),
        (
            200,
            json!({
                "format": "c2sp.org/tlog-checkpoint",
                "world_id": WORLD,
                "origin": format!("agentciv/{WORLD}"),
                "tree_size": 2,
                "root_hash_sha256": head2.root_hash_sha256,
                "consistency_proof": [encode_sha256_hex(&l2[1])],
                "signed_head": head2
            })
            .to_string(),
        ),
    );
    let server = LoopbackServer::start(routes);

    let cfg = dir.path().join("cfg.json");
    fs::write(
        &cfg,
        serde_json::to_string_pretty(&json!({
            "origin": server.origin,
            "world_id": WORLD,
            "token": "secret-token-value-12345",
            "host_key_ids": [host_key.key_id()],
            "now": SIGNED_AT_STR,
            "max_age_seconds": 300
        }))
        .unwrap(),
    )
    .unwrap();

    // Rollback 2 -> 1 must be refused as split_view, never accepted as extends.
    let out = Command::new(reader_bin())
        .args([
            "fetch-checkpoint",
            cfg.to_str().unwrap(),
            head2_path.to_str().unwrap(),
        ])
        .output()
        .expect("rollback 2->1");
    assert!(!out.status.success());
    let report: Value = serde_json::from_slice(&out.stdout).expect("json");
    assert_eq!(report["valid"], false);
    assert_eq!(report["code"], "split_view");
    assert_eq!(report["split_view_detected"], true);

    // Rollback 2 -> 0 (empty tree) must also be refused as split_view.
    let mut routes0 = BTreeMap::new();
    routes0.insert(
        "/checkpoint?from_size=2".to_owned(),
        (
            200,
            json!({
                "format": "c2sp.org/tlog-checkpoint",
                "world_id": WORLD,
                "origin": format!("agentciv/{WORLD}"),
                "tree_size": 0,
                "root_hash_sha256": head0.root_hash_sha256,
                "consistency_proof": [],
                "signed_head": head0
            })
            .to_string(),
        ),
    );
    let server0 = LoopbackServer::start(routes0);
    let cfg0 = dir.path().join("cfg0.json");
    fs::write(
        &cfg0,
        serde_json::to_string_pretty(&json!({
            "origin": server0.origin,
            "world_id": WORLD,
            "token": "secret-token-value-12345",
            "host_key_ids": [host_key.key_id()],
            "now": SIGNED_AT_STR,
            "max_age_seconds": 300
        }))
        .unwrap(),
    )
    .unwrap();
    let out0 = Command::new(reader_bin())
        .args([
            "fetch-checkpoint",
            cfg0.to_str().unwrap(),
            head2_path.to_str().unwrap(),
        ])
        .output()
        .expect("rollback 2->0");
    assert!(!out0.status.success());
    let report0: Value = serde_json::from_slice(&out0.stdout).expect("json");
    assert_eq!(report0["valid"], false);
    assert_eq!(report0["code"], "split_view");
    assert_eq!(report0["split_view_detected"], true);

    // 2. Stale previous head (10,000s old > max_age 300s) still verifies against fresh head2.
    let out_stale = Command::new(reader_bin())
        .args([
            "fetch-checkpoint",
            cfg.to_str().unwrap(),
            head1_stale_path.to_str().unwrap(),
        ])
        .output()
        .expect("stale prev -> fresh head2");
    assert!(
        out_stale.status.success(),
        "stdout: {} stderr: {}",
        String::from_utf8_lossy(&out_stale.stdout),
        String::from_utf8_lossy(&out_stale.stderr)
    );
    let report_stale: Value = serde_json::from_slice(&out_stale.stdout).expect("json");
    assert_eq!(report_stale["valid"], true);
    assert_eq!(report_stale["relation_to_previous"], "extends");

    // 3. Missing Cache-Control: no-store with bearer token is refused.
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind raw");
    let raw_addr = listener.local_addr().expect("raw addr");
    let body_clone = json!({
        "format": "c2sp.org/tlog-checkpoint",
        "world_id": WORLD,
        "origin": format!("agentciv/{WORLD}"),
        "tree_size": 2,
        "root_hash_sha256": head2.root_hash_sha256,
        "signed_head": head2
    })
    .to_string();
    let raw_handle = thread::spawn(move || {
        if let Ok((mut stream, _)) = listener.accept() {
            let mut buf = [0u8; 4096];
            let _ = stream.read(&mut buf);
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body_clone}",
                body_clone.len()
            );
            let _ = stream.write_all(resp.as_bytes());
        }
    });
    let no_cache_cfg = dir.path().join("cfg-nocache.json");
    fs::write(
        &no_cache_cfg,
        serde_json::to_string_pretty(&json!({
            "origin": format!("http://{raw_addr}"),
            "world_id": WORLD,
            "token": "secret-token-value-12345",
            "host_key_ids": [host_key.key_id()],
            "now": SIGNED_AT_STR
        }))
        .unwrap(),
    )
    .unwrap();
    let out_nc = Command::new(reader_bin())
        .args(["fetch-checkpoint", no_cache_cfg.to_str().unwrap()])
        .output()
        .expect("missing no-store");
    let _ = raw_handle.join();
    assert!(!out_nc.status.success());
    let err_nc: Value = serde_json::from_slice(&out_nc.stderr).expect("stderr json");
    assert_eq!(err_nc["code"], "missing_no_store");

    // 4. Reflected bearer token in checkpoint response is refused.
    let mut reflect_routes = BTreeMap::new();
    reflect_routes.insert(
        "/checkpoint".to_owned(),
        (
            200,
            json!({
                "format": "c2sp.org/tlog-checkpoint",
                "world_id": WORLD,
                "origin": format!("agentciv/{WORLD}"),
                "tree_size": 2,
                "root_hash_sha256": head2.root_hash_sha256,
                "note": "leaked secret-token-value-12345",
                "signed_head": head2
            })
            .to_string(),
        ),
    );
    let reflect_server = LoopbackServer::start(reflect_routes);
    let reflect_cfg = dir.path().join("cfg-reflect.json");
    fs::write(
        &reflect_cfg,
        serde_json::to_string_pretty(&json!({
            "origin": reflect_server.origin,
            "world_id": WORLD,
            "token": "secret-token-value-12345",
            "host_key_ids": [host_key.key_id()],
            "now": SIGNED_AT_STR
        }))
        .unwrap(),
    )
    .unwrap();
    let out_ref = Command::new(reader_bin())
        .args(["fetch-checkpoint", reflect_cfg.to_str().unwrap()])
        .output()
        .expect("reflected token");
    assert!(!out_ref.status.success());
    let err_ref: Value = serde_json::from_slice(&out_ref.stderr).expect("stderr json");
    assert_eq!(err_ref["code"], "credential_reflected");

    // 5. fetch-referral refuses userinfo (`@`) and non-canonical loopback URLs.
    let ref_key = test_key(SealAlgorithm::Ed25519, "cli-ref-bad-url");
    for bad_url in [
        "http://@127.0.0.1:8080/.well-known/agentciv-referral.json",
        "http://0x7f000001:8080/.well-known/agentciv-referral.json",
        "http://127.1:8080/.well-known/agentciv-referral.json",
    ] {
        let bad_cfg = dir.path().join("fetch-ref-bad.json");
        fs::write(
            &bad_cfg,
            serde_json::to_string_pretty(&json!({
                "referral_url": bad_url,
                "trusted_key_ids": [ref_key.key_id()],
                "evaluate_at": "2026-12-01T00:05:00Z"
            }))
            .unwrap(),
        )
        .unwrap();
        let out = Command::new(reader_bin())
            .args(["fetch-referral", bad_cfg.to_str().unwrap()])
            .output()
            .expect("fetch-referral bad url");
        assert!(!out.status.success(), "accepted bad url: {bad_url}");
        let err: Value = serde_json::from_slice(&out.stderr).expect("stderr json");
        assert_eq!(err["code"], "invalid_origin", "url: {bad_url}");
    }
}
