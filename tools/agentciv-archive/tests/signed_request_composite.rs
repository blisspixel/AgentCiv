//! Cross-check: the archive's RFC 10073 composite verifier agrees with the
//! signed-request vectors in `conformance/vectors/signed-request-vectors.json`.
//!
//! The loopback hosts verify `ed25519+ml-dsa-65` request signatures with their
//! own copy of the composite framing. This test runs every composite signature
//! in those vectors through `agentciv-archive`'s
//! `verify_composite_mldsa65_ed25519` with an empty application context, so the
//! two implementations are checked against the same bytes: each signature the
//! signer produced verifies, and each request signature that the vectors expect
//! to fail cryptographically fails here too.

#![cfg(feature = "pq-seal")]

use agentciv_archive::decode_base64_canonical;
use agentciv_archive::seal_crypto::{
    COMPOSITE_LABEL_MLDSA65_ED25519_SHA512, verify_composite_mldsa65_ed25519,
};
use serde_json::Value;

const VECTORS: &str = include_str!("../../../conformance/vectors/signed-request-vectors.json");
const HYBRID: &str = "ed25519+ml-dsa-65";

fn header<'a>(case: &'a Value, name: &str) -> Vec<&'a str> {
    case["request"]["headers"]
        .as_array()
        .expect("headers")
        .iter()
        .filter(|pair| {
            pair[0]
                .as_str()
                .is_some_and(|header| header.eq_ignore_ascii_case(name))
        })
        .filter_map(|pair| pair[1].as_str())
        .collect()
}

#[test]
fn archive_composite_verifier_agrees_with_the_signed_request_vectors() {
    let document: Value = serde_json::from_str(VECTORS).expect("vectors parse");
    let keys: Vec<&Value> = document["keys"].as_array().expect("keys").iter().collect();
    let key_of = |name: &str| {
        keys.iter()
            .find(|key| key["name"] == name)
            .copied()
            .expect("listed key")
    };
    let mut signer_checked = 0;
    let mut request_checked = 0;
    for case in document["cases"].as_array().expect("cases") {
        let id = case["id"].as_str().expect("id");
        let signer = &case["signer"];
        let key = key_of(signer["key"].as_str().expect("key"));
        if key["alg"] != HYBRID {
            continue;
        }
        let public_key =
            decode_base64_canonical(key["public_key_b64"].as_str().expect("key")).expect("key");
        let preimage = signer["signed_preimage_utf8"]
            .as_str()
            .expect("preimage")
            .as_bytes();
        let signature = decode_base64_canonical(signer["signature_b64"].as_str().expect("sig"))
            .expect("signature");
        assert_eq!(
            verify_composite_mldsa65_ed25519(&public_key, preimage, b"", &signature),
            Ok(()),
            "{id}: signer signature"
        );
        signer_checked += 1;

        // A request that reaches the signature check with the composite tag and the
        // signer's own key id over the signer's preimage: the archive must agree with
        // the expected outcome.
        let sent_alg = header(case, "X-AgentCiv-Alg");
        let sent_key = header(case, "X-AgentCiv-Key-Id");
        let sent_sig = header(case, "X-AgentCiv-Sig");
        let host_preimage = case["host_preimage_utf8"].as_str();
        if sent_alg != [HYBRID]
            || sent_key != [signer["key_id"].as_str().expect("key id")]
            || sent_sig.len() != 1
            || host_preimage.is_none()
        {
            continue;
        }
        let reason = case["expected"]["reason"].as_str();
        if matches!(
            reason,
            Some("unknown_key" | "alg_mismatch" | "timestamp_skew")
        ) {
            continue;
        }
        let Ok(sent) = decode_base64_canonical(sent_sig[0]) else {
            continue;
        };
        let verified = verify_composite_mldsa65_ed25519(
            &public_key,
            host_preimage.expect("host preimage").as_bytes(),
            b"",
            &sent,
        )
        .is_ok();
        let expected_valid = case["expected"]["valid"] == true || reason == Some("nonce_replayed");
        assert_eq!(verified, expected_valid, "{id}: request signature");
        request_checked += 1;
    }
    assert!(signer_checked >= 10, "{signer_checked}");
    assert!(request_checked >= 8, "{request_checked}");
    assert_eq!(
        COMPOSITE_LABEL_MLDSA65_ED25519_SHA512,
        b"COMPSIG-MLDSA65-Ed25519-SHA512"
    );
}
