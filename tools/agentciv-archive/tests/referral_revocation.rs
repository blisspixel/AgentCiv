use std::fs;
use std::path::PathBuf;
use std::process::Command;

use agentciv_archive::PQ_SEAL_ENABLED;
use agentciv_archive::issue::{MlDsaRandomness, SealKey};
use agentciv_archive::referral::{
    ReferralError, ReferralOptions, SignReferralOptions, sign_referral,
    verify_referral_with_default_verifier,
};
use agentciv_archive::referral_revocation::{
    REVOCATION_VERSION, RevocationOptions, SignRevocationOptions, build_revocation_preimage,
    parse_referral_revocation_list, sign_referral_revocation,
    verify_referral_revocation_with_default_verifier,
};
use agentciv_archive::seal::SealAlgorithm;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tempfile::tempdir;

const VECTORS_PATH: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../conformance/vectors/peer-referral-revocation-vectors.json"
);
const CREATED: &str = "2026-12-01T00:00:00Z";
const NOW: i64 = 1_796_169_600; // 2026-12-02T00:00:00Z
const REF_ID: &str = "7b1e5c2a-9d43-4f6e-8a10-3c5d7e9f0b21";
const OTHER_REF_ID: &str = "8c2f6d3b-ae54-407f-9b21-4d6e8f0a1c32";

fn archive_bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_agentciv-archive"))
}

#[cfg(feature = "pq-seal")]
fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn test_key(alg: SealAlgorithm, label: &str) -> SealKey {
    let seed: [u8; 32] = Sha256::digest(label.as_bytes()).into();
    let private = match alg {
        SealAlgorithm::Ed25519MlDsa65 => [seed, seed].concat(),
        _ => seed.to_vec(),
    };
    SealKey::from_private_key(alg, &private, CREATED).expect("test key")
}

#[cfg(feature = "pq-seal")]
fn build_vectors() -> String {
    let ed = test_key(SealAlgorithm::Ed25519, "vec-rev-ed");
    let mldsa = test_key(SealAlgorithm::MlDsa65, "vec-rev-mldsa");
    let comp = test_key(SealAlgorithm::Ed25519MlDsa65, "vec-rev-comp");
    let stranger = test_key(SealAlgorithm::Ed25519, "vec-rev-stranger");

    let draft = json!({
        "revocation_version": REVOCATION_VERSION,
        "content_trust": "untrusted_peer_referral_revocation",
        "outside_systems": "not_granted",
        "sequence": 1,
        "issued_at": "2026-12-01T00:00:00Z",
        "not_after": "2026-12-15T00:00:00Z",
        "revoked": [
            {
                "referral_id": REF_ID,
                "revoked_at": "2026-12-01T00:00:00Z",
                "reason": "Synthetic vector revocation; not a real room."
            }
        ]
    })
    .to_string();
    let opts = SignRevocationOptions {
        now: NOW,
        randomness: MlDsaRandomness::ZeroForTestVectors,
    };
    let signed_ed = sign_referral_revocation(&draft, &ed, &opts).expect("ed");
    let signed_mldsa = sign_referral_revocation(&draft, &mldsa, &opts).expect("mldsa");
    let signed_comp = sign_referral_revocation(&draft, &comp, &opts).expect("comp");
    let parsed_ed = parse_referral_revocation_list(&signed_ed.file).expect("parse ed");
    let preimage_ed = build_revocation_preimage(&parsed_ed);
    let tampered_ed = signed_ed.file.replace(REF_ID, OTHER_REF_ID);

    let cases = vec![
        json!({
            "id": "valid-ed25519",
            "description": "Ed25519 signed referral revocation list with exact preimage",
            "requires_feature": null,
            "revocation_json": signed_ed.file,
            "options": { "now": NOW, "trusted_key_ids": [ed.key_id()] },
            "expected": {
                "valid": true,
                "preimage_utf8": preimage_ed,
                "signed_sha256": sha256_hex(preimage_ed.as_bytes()),
                "revoked_referral_ids": [REF_ID]
            }
        }),
        json!({
            "id": "valid-ml-dsa-65",
            "description": "ML-DSA-65 signed referral revocation list",
            "requires_feature": "pq-seal",
            "revocation_json": signed_mldsa.file,
            "options": { "now": NOW, "trusted_key_ids": [mldsa.key_id()] },
            "expected": { "valid": true, "revoked_referral_ids": [REF_ID] }
        }),
        json!({
            "id": "valid-composite",
            "description": "RFC 10073 ed25519+ml-dsa-65 composite signed referral revocation list",
            "requires_feature": "pq-seal",
            "revocation_json": signed_comp.file,
            "options": { "now": NOW, "trusted_key_ids": [comp.key_id()] },
            "expected": { "valid": true, "revoked_referral_ids": [REF_ID] }
        }),
        json!({
            "id": "reject-tampered-referral-id",
            "description": "Altering a signed revoked referral_id fails cryptographic verification",
            "requires_feature": null,
            "revocation_json": tampered_ed,
            "options": { "now": NOW, "trusted_key_ids": [ed.key_id()] },
            "expected": { "valid": false, "error": "cryptographic_verification_failed" }
        }),
        json!({
            "id": "reject-untrusted-signer",
            "description": "Valid signature from unpinned referrer key is refused",
            "requires_feature": null,
            "revocation_json": signed_ed.file,
            "options": { "now": NOW, "trusted_key_ids": [stranger.key_id()] },
            "expected": { "valid": false, "error": "untrusted_referrer" }
        }),
        json!({
            "id": "reject-expired",
            "description": "Revocation list evaluated past not_after is refused",
            "requires_feature": null,
            "revocation_json": signed_ed.file,
            "options": { "now": NOW + 20 * 86_400, "trusted_key_ids": [ed.key_id()] },
            "expected": { "valid": false, "error": "revocation_list_expired" }
        }),
        json!({
            "id": "reject-not-yet-valid",
            "description": "Revocation list evaluated more than 300s before issued_at is refused",
            "requires_feature": null,
            "revocation_json": signed_ed.file,
            "options": { "now": 1_796_083_200 - 301, "trusted_key_ids": [ed.key_id()] },
            "expected": { "valid": false, "error": "not_yet_valid" }
        }),
    ];

    let doc = json!({
        "vector_version": "agentciv-peer-referral-revocation-vectors/0.1",
        "note": "Deterministic test-only keys derived from fixed public labels.",
        "cases": cases
    });
    let mut text = serde_json::to_string_pretty(&doc).expect("serialize");
    text.push('\n');
    text
}

#[test]
fn recorded_revocation_vectors_match_and_verify() {
    #[cfg(feature = "pq-seal")]
    {
        let regenerated = build_vectors();
        if std::env::var("AGENTCIV_WRITE_VECTORS").as_deref() == Ok("1") {
            fs::write(VECTORS_PATH, &regenerated).expect("write revocation vectors");
        } else {
            let existing = fs::read_to_string(VECTORS_PATH).expect("read revocation vectors");
            assert_eq!(
                existing, regenerated,
                "peer-referral-revocation-vectors.json drifted"
            );
        }
    }

    let raw = fs::read_to_string(VECTORS_PATH).expect("read revocation vectors");
    let doc: Value = serde_json::from_str(&raw).expect("parse vectors");
    let cases = doc["cases"].as_array().expect("cases");
    assert!(cases.len() >= 7);

    for case in cases {
        let id = case["id"].as_str().unwrap();
        let text = case["revocation_json"].as_str().unwrap();
        let trusted: Vec<String> = case["options"]["trusted_key_ids"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap().to_owned())
            .collect();
        let now = case["options"]["now"].as_i64().unwrap();
        let res = verify_referral_revocation_with_default_verifier(
            text,
            &RevocationOptions {
                now,
                trusted_key_ids: &trusted,
            },
        );
        let expected = &case["expected"];
        if !case["requires_feature"].is_null() && !PQ_SEAL_ENABLED {
            assert_eq!(
                res.unwrap_err().code(),
                "unsupported_algorithm",
                "case {id}"
            );
        } else if expected["valid"] == true {
            let report = res.unwrap_or_else(|e| panic!("case {id} failed: {e}"));
            if let Some(pre) = expected["preimage_utf8"].as_str() {
                let parsed = parse_referral_revocation_list(text).unwrap();
                assert_eq!(build_revocation_preimage(&parsed), pre, "case {id}");
                assert_eq!(
                    report.signed_sha256,
                    expected["signed_sha256"].as_str().unwrap(),
                    "case {id}"
                );
            }
        } else {
            assert_eq!(
                res.unwrap_err().code(),
                expected["error"].as_str().unwrap(),
                "case {id}"
            );
        }
    }
}

#[test]
fn cli_revoke_referral_and_verify_with_revocations_work_end_to_end() {
    let dir = tempdir().expect("tempdir");
    let key = test_key(SealAlgorithm::Ed25519, "cli-rev-key");
    let other_key = test_key(SealAlgorithm::Ed25519, "cli-rev-other-key");
    let key_path = dir.path().join("key.json");
    agentciv_archive::issue::files::write_new(&key_path, key.to_key_file().as_bytes(), true)
        .expect("write key");

    // Sign two referrals from the same key: REF_ID (will be revoked) and OTHER_REF_ID (stays valid).
    let make_ref = |id: &str| {
        let draft = json!({
            "referral_version": "agentciv-peer-referral/0.1-draft",
            "referral_id": id,
            "content_trust": "untrusted_peer_referral",
            "outside_systems": "not_granted",
            "world_id": "civ:rev-test.01",
            "profile": "http-commons/0.1-draft",
            "endpoint_url": "https://commons.example.org/worlds/rev",
            "retention_seconds": 604800,
            "issued_at": "2026-12-01T00:00:00Z",
            "expires_at": "2026-12-20T00:00:00Z"
        })
        .to_string();
        sign_referral(
            &draft,
            &key,
            &SignReferralOptions {
                now: NOW,
                randomness: MlDsaRandomness::ZeroForTestVectors,
            },
        )
        .expect("sign ref")
        .file
    };
    let ref1_path = dir.path().join("ref1.json");
    let ref2_path = dir.path().join("ref2.json");
    fs::write(&ref1_path, make_ref(REF_ID)).unwrap();
    fs::write(&ref2_path, make_ref(OTHER_REF_ID)).unwrap();

    // Issue revocation list via CLI `revoke-referral`.
    let rev_draft_path = dir.path().join("rev-draft.json");
    let rev_out_path = dir.path().join("revocations.json");
    fs::write(
        &rev_draft_path,
        serde_json::to_string_pretty(&json!({
            "revocation_version": REVOCATION_VERSION,
            "content_trust": "untrusted_peer_referral_revocation",
            "outside_systems": "not_granted",
            "sequence": 1,
            "issued_at": "2026-12-01T12:00:00Z",
            "not_after": "2026-12-15T12:00:00Z",
            "revoked": [{"referral_id": REF_ID, "revoked_at": "2026-12-01T12:00:00Z"}]
        }))
        .unwrap(),
    )
    .unwrap();
    let out = Command::new(archive_bin())
        .args([
            "revoke-referral",
            rev_draft_path.to_str().unwrap(),
            key_path.to_str().unwrap(),
            "--out",
            rev_out_path.to_str().unwrap(),
            "--now",
            "2026-12-02T00:00:00Z",
        ])
        .output()
        .expect("revoke-referral");
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let report: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(report["issued"], true);
    assert_eq!(report["self_verified"], true);

    // Verify revocation list standalone via CLI `verify-referral-revocations`.
    let out = Command::new(archive_bin())
        .args([
            "verify-referral-revocations",
            rev_out_path.to_str().unwrap(),
            "--trusted-key-id",
            key.key_id(),
            "--now",
            "2026-12-02T00:00:00Z",
        ])
        .output()
        .expect("verify-referral-revocations");
    assert!(out.status.success());

    // Revoked referral REF_ID is refused with referral_revoked before expiry.
    let out = Command::new(archive_bin())
        .args([
            "verify-referral",
            ref1_path.to_str().unwrap(),
            "--trusted-key-id",
            key.key_id(),
            "--revocations",
            rev_out_path.to_str().unwrap(),
            "--now",
            "2026-12-02T00:00:00Z",
        ])
        .output()
        .expect("verify revoked");
    assert!(!out.status.success());
    let report: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(report["error"], "referral_revoked");

    // Unrevoked referral OTHER_REF_ID passes with revocation_checked: true!
    let out = Command::new(archive_bin())
        .args([
            "verify-referral",
            ref2_path.to_str().unwrap(),
            "--trusted-key-id",
            key.key_id(),
            "--revocations",
            rev_out_path.to_str().unwrap(),
            "--now",
            "2026-12-02T00:00:00Z",
        ])
        .output()
        .expect("verify unrevoked");
    assert!(out.status.success());
    let report: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(report["valid"], true);
    assert_eq!(report["revocation_checked"], true);

    // Mismatched revocation signer (even if also pinned!) is refused with revocation_signer_mismatch.
    let other_rev = sign_referral_revocation(
        &fs::read_to_string(&rev_draft_path).unwrap(),
        &other_key,
        &SignRevocationOptions {
            now: NOW,
            randomness: MlDsaRandomness::ZeroForTestVectors,
        },
    )
    .expect("other rev");
    let both_pins = [key.key_id().to_owned(), other_key.key_id().to_owned()];
    assert_eq!(
        verify_referral_with_default_verifier(
            &fs::read_to_string(&ref2_path).unwrap(),
            &ReferralOptions {
                now: NOW,
                trusted_key_ids: &both_pins,
                audiences: &[],
                require_audience: false,
                seen: None,
                revocations: Some(&other_rev.file),
            },
        ),
        Err(ReferralError::RevocationSignerMismatch)
    );
}
