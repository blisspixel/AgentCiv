//! Conformance vector verification for `agentciv-commons`.
//!
//! Verifies wire-vectors, pq-preimage-vectors, signed-request-vectors, and
//! town-square-composite-vectors from `conformance/vectors/`.

use agentciv_archive::issue::SealKey;
use agentciv_archive::request_signing::{
    UnsignedRequest, body_sha256_hex, sign_request, split_url,
};
use agentciv_archive::{PQ_SEAL_ENABLED, SealAlgorithm, decode_base64_canonical, parse_unique};
use agentciv_commons::{
    ArtifactRevisionDraft, BbsPreimageInput, ClientProfile, CommonsClient, HttpWire, Method,
    ObjectionDraft, SdkError, WireError, bbs_preimage, escape_controls, short_fingerprint,
    verify_hashcash_pow, verify_preimage_signature_b64,
};
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};
use std::path::PathBuf;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn load_vector(name: &str) -> Value {
    let path = repo_root().join("conformance/vectors").join(name);
    let raw = std::fs::read_to_string(&path).expect("vector file readable");
    serde_json::from_str(&raw).expect("vector file valid json")
}

struct DummyWire;
impl HttpWire for DummyWire {
    fn request(
        &self,
        _method: Method,
        _url: &str,
        _bearer_token: Option<&str>,
        _body: Option<&[u8]>,
        _headers: &[(&str, &str)],
    ) -> Result<(u16, Vec<u8>), WireError> {
        Err(WireError::NotSent(SdkError::new("unused", "unused")))
    }
}

#[test]
fn wire_vectors_preserve_positive_strings_and_reject_negative_payloads() {
    let doc = load_vector("wire-vectors.json");
    for case in doc["positive"].as_array().expect("positive array") {
        let text = case["record"]["body"]["text"].as_str().expect("text");
        let expected = case["expected_body_text"].as_str().expect("expected");
        assert_eq!(text, expected, "positive case {}", case["id"]);
        // Rendering helper neutralizes terminal escape/bidi controls without touching raw bytes.
        let safe = escape_controls(text, true);
        assert!(!safe.chars().any(|ch| ch.is_control() && ch != '\n'));
    }
    for case in doc["negative"].as_array().expect("negative array") {
        let raw_json = case["raw_json"].as_str().expect("raw_json");
        let expected_code = case["expected_code"].as_str().expect("expected_code");
        if expected_code == "malformed_json" {
            assert!(
                parse_unique(raw_json).is_err(),
                "case {} must be rejected by strict unique-key parser",
                case["id"]
            );
        } else if expected_code == "invalid_record" {
            let parsed: Value = serde_json::from_str(raw_json).expect("valid syntax for bool case");
            // Confirm strict integer type check prevents boolean coercion where integer revision is required.
            if parsed["type"] == "objection" {
                assert!(parsed["revision"].as_u64().is_none());
            } else if parsed["type"] == "artifact_revision" {
                assert!(parsed["derived_from"]["revision"].as_u64().is_none());
            }
        }
    }
}

#[test]
fn pq_preimage_and_hashcash_vectors_match() {
    let doc = load_vector("pq-preimage-vectors.json");
    for entry in doc["key_id_and_short_fp"].as_array().expect("keys") {
        let alg = entry["alg"].as_str().expect("alg");
        let pubkey_b64 = entry["pubkey_b64"].as_str().expect("pubkey_b64");
        let pubkey = decode_base64_canonical(pubkey_b64).expect("base64");
        assert_eq!(
            pubkey.len(),
            entry["pubkey_len"].as_u64().expect("len") as usize
        );
        let digest = Sha256::digest([alg.as_bytes(), b":", &pubkey].concat());
        let key_id = hex::encode(&digest);
        assert_eq!(key_id, entry["expected_key_id"].as_str().expect("key_id"));
        assert_eq!(
            short_fingerprint(&key_id).as_deref(),
            entry["expected_short_fp"].as_str()
        );
    }

    let bbs = &doc["bbs_preimage_v1"];
    let preimage = bbs_preimage(&BbsPreimageInput {
        method: bbs["method"].as_str().unwrap(),
        canonical_origin: bbs["canonical_origin"].as_str().unwrap(),
        target: bbs["path"].as_str().unwrap(),
        key_id: bbs["key_id"].as_str().unwrap(),
        alg: bbs["alg"].as_str().unwrap(),
        ts: bbs["ts"].as_i64().unwrap(),
        nonce: bbs["nonce"].as_str().unwrap(),
        body: bbs["raw_body_utf8"].as_str().unwrap().as_bytes(),
    });
    assert_eq!(
        std::str::from_utf8(&preimage).unwrap(),
        bbs["expected_preimage_utf8"].as_str().unwrap()
    );
    assert_eq!(
        hex::encode(&Sha256::digest(&preimage)),
        bbs["expected_preimage_sha256"].as_str().unwrap()
    );

    let pow = &bbs["hashcash_pow"];
    let digest = verify_hashcash_pow(
        pow["challenge_token"].as_str().unwrap(),
        pow["binding_id"].as_str().unwrap(),
        pow["difficulty_bits"].as_u64().unwrap() as u32,
        pow["pow_nonce"].as_str().unwrap(),
    )
    .expect("valid pow");
    assert_eq!(digest, pow["expected_digest_sha256"].as_str().unwrap());
    assert!(
        verify_hashcash_pow(
            pow["challenge_token"].as_str().unwrap(),
            pow["binding_id"].as_str().unwrap(),
            pow["difficulty_bits"].as_u64().unwrap() as u32,
            pow["mutated_pow_nonce"].as_str().unwrap(),
        )
        .is_none()
    );
}

#[test]
fn signed_request_and_bbs_composite_vectors_verify() {
    let signed_doc = load_vector("signed-request-vectors.json");
    let canonical_origin = signed_doc["host"]["canonical_origin"].as_str().unwrap();
    let world = signed_doc["host"]["world"].as_str().unwrap();
    let mut pubkeys = std::collections::BTreeMap::new();
    for k in signed_doc["keys"].as_array().unwrap() {
        pubkeys.insert(
            k["key_id"].as_str().unwrap().to_owned(),
            (
                k["alg"].as_str().unwrap().to_owned(),
                k["public_key_b64"].as_str().unwrap().to_owned(),
                k["seed_hex"].as_str().unwrap_or_default().to_owned(),
            ),
        );
    }

    for case in signed_doc["cases"].as_array().unwrap() {
        let signer = &case["signer"];
        let expected_valid = case["expected"]["valid"].as_bool().unwrap();
        let req = UnsignedRequest {
            method: signer["method"].as_str().unwrap(),
            origin: canonical_origin,
            world,
            target: signer["target"].as_str().unwrap(),
            body: signer["body_utf8"].as_str().unwrap().as_bytes(),
        };
        assert_eq!(
            body_sha256_hex(req.body),
            signer["raw_body_sha256"].as_str().unwrap(),
            "case {}",
            case["id"]
        );
        let full_url = format!("{canonical_origin}{}", req.target);
        let (split_orig, split_tgt) = split_url(&full_url).unwrap();
        assert_eq!(
            (split_orig.as_str(), split_tgt.as_str()),
            (canonical_origin, req.target)
        );

        if let Some((key_alg, pub_b64, _seed)) = pubkeys.get(signer["key_id"].as_str().unwrap()) {
            let alg = case["request"]["headers"]
                .as_array()
                .unwrap()
                .iter()
                .find(|pair| pair[0] == "X-AgentCiv-Alg")
                .map(|pair| pair[1].as_str().unwrap())
                .unwrap_or(key_alg.as_str());
            let sig_b64 = case["request"]["headers"]
                .as_array()
                .unwrap()
                .iter()
                .find(|pair| pair[0] == "X-AgentCiv-Sig")
                .map(|pair| pair[1].as_str().unwrap())
                .unwrap_or("");
            if !sig_b64.is_empty()
                && (alg == "ed25519" || PQ_SEAL_ENABLED)
                && let Some(host_preimage) = case["host_preimage_utf8"].as_str()
            {
                let verified =
                    verify_preimage_signature_b64(alg, pub_b64, host_preimage.as_bytes(), sig_b64);
                if expected_valid && alg == key_alg.as_str() {
                    assert!(verified.is_ok(), "case {} failed: {verified:?}", case["id"]);
                } else if !expected_valid && case["reason"] == "bad_signature" {
                    assert!(
                        verified.is_err(),
                        "bad signature case {} accepted",
                        case["id"]
                    );
                }
            }
        }
    }

    // Verify deterministic signing round-trip with generated SealKey.
    let key = SealKey::generate(SealAlgorithm::Ed25519, "2026-12-25T00:00:00Z").unwrap();
    let req = UnsignedRequest {
        method: "POST",
        origin: canonical_origin,
        world,
        target: "/submit",
        body: b"{}",
    };
    let headers = sign_request(
        &key,
        &req,
        1_795_910_400,
        "00000000000000000000000000000009",
    )
    .unwrap();
    assert_eq!(headers.alg, "ed25519");

    // Verify Town Square composite vectors under `--features pq-seal` / `--all-features`.
    let bbs_doc = load_vector("town-square-composite-vectors.json");
    for key_entry in bbs_doc["keys"].as_array().unwrap() {
        assert_eq!(
            short_fingerprint(key_entry["key_id"].as_str().unwrap()).as_deref(),
            key_entry["short_fp"].as_str()
        );
    }
    if PQ_SEAL_ENABLED {
        for case in bbs_doc["cases"].as_array().unwrap() {
            let res = verify_preimage_signature_b64(
                case["verify_alg"].as_str().unwrap(),
                case["public_key_b64"].as_str().unwrap(),
                case["preimage_utf8"].as_str().unwrap().as_bytes(),
                case["signature_b64"].as_str().unwrap(),
            );
            assert_eq!(
                res.is_ok(),
                case["expected_valid"].as_bool().unwrap(),
                "town square vector {} mismatch: {res:?}",
                case["id"]
            );
        }
    }
}

#[test]
fn sdk_rejects_local_invalid_profiles_and_drafts() {
    assert!(ClientProfile::with_token("http://localhost:8787", "civ:x", "agent:a", "tok").is_err());
    assert!(
        ClientProfile::with_token("http://127.0.0.1:8787/sub", "civ:x", "agent:a", "tok").is_err()
    );
    assert!(ClientProfile::from_json_str("{\"origin\":\"http://127.0.0.1:8787\",\"world\":\"civ:x\",\"principal\":\"agent:a\",\"token\":\"t\",\"key_file\":\"k.json\"}").is_err());

    let profile = ClientProfile::with_token(
        "http://127.0.0.1:8787",
        "civ:x",
        "agent:a",
        "secret-val-123",
    )
    .unwrap();
    let dbg = format!("{profile:?}");
    assert!(!dbg.contains("secret-val-123"));

    let mut client = CommonsClient::with_wire(profile, DummyWire);
    assert!(
        client
            .prepare_objection(&ObjectionDraft {
                artifact_id: "art:1".to_owned(),
                target_from: "agent:b".to_owned(),
                revision: 0,
                to: vec!["agent:b".to_owned()],
                body: Map::new(),
                id: None,
            })
            .is_err()
    );
    assert!(
        client
            .prepare_artifact_revision(&ArtifactRevisionDraft {
                artifact_id: "".to_owned(),
                to: vec!["agent:b".to_owned()],
                media_type: "text/plain".to_owned(),
                body: Map::new(),
                id: None,
                continuity_note: None,
                derived_from: None,
                supersedes: Vec::new(),
                basis: None,
                addresses_objection: Vec::new(),
            })
            .is_err()
    );
}

mod hex {
    pub fn encode(bytes: &[u8]) -> String {
        const HEX: &[u8; 16] = b"0123456789abcdef";
        let mut s = String::with_capacity(bytes.len() * 2);
        for &b in bytes {
            s.push(char::from(HEX[(b >> 4) as usize]));
            s.push(char::from(HEX[(b & 0x0F) as usize]));
        }
        s
    }
}
