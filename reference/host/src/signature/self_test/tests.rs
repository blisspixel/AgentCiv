//! The embedded known-answer cases and how a wrong verifier fails them.

use serde_json::Value;

use super::*;

fn archive_vectors() -> Value {
    serde_json::from_str(include_str!(
        "../../../../../conformance/vectors/archive-seal-crypto-vectors.json"
    ))
    .expect("archive vectors parse")
}

fn hex_to_b64(text: &Value) -> String {
    let text = text.as_str().expect("hex");
    let bytes: Vec<u8> = (0..text.len())
        .step_by(2)
        .map(|index| u8::from_str_radix(&text[index..index + 2], 16).expect("hex byte"))
        .collect();
    super::super::b64_encode(&bytes)
}

#[test]
fn every_algorithm_passes_with_the_request_verifier() {
    for answer in &KNOWN_ANSWERS {
        assert!(passes(answer, verify_raw), "{}", answer.alg.as_str());
        assert!(passes_self_test(answer.alg));
    }
    assert_eq!(
        KNOWN_ANSWERS.map(|answer| answer.alg),
        SignatureAlg::ALL,
        "one entry per algorithm, in order"
    );
    assert!(failed_algorithms(&[]).is_empty());
    assert_eq!(
        failed_algorithms(&[SignatureAlg::MlDsa65]),
        vec![SignatureAlg::MlDsa65]
    );
    assert_eq!(failed_algorithms(&SignatureAlg::ALL), SignatureAlg::ALL);
}

/// The compiled-in bytes are the RFC values kept, with their license, in the
/// archive seal vectors.
#[test]
fn embedded_cases_match_the_conformance_vectors() {
    let document = archive_vectors();
    let rfc8032 = &document["rfc8032_ed25519"]["tests"][0];
    assert_eq!(rfc8032["name"], "TEST 1");
    assert_eq!(rfc8032["message_hex"], "");
    assert_eq!(hex_to_b64(&rfc8032["public_key_hex"]), ED25519_PUBLIC_KEY);
    assert_eq!(hex_to_b64(&rfc8032["signature_hex"]), ED25519_SIGNATURE);
    let appendix = &document["rfc10073_appendix_e"];
    assert_eq!(
        canonical_b64decode(appendix["m"].as_str().expect("m")).expect("m"),
        APPENDIX_E_MESSAGE
    );
    let case = |id: &str| {
        appendix["tests"]
            .as_array()
            .expect("tests")
            .iter()
            .find(|test| test["tcId"] == id)
            .expect("Appendix E case")
            .clone()
    };
    let ml_dsa = case("id-ML-DSA-65");
    assert_eq!(ml_dsa["pk"], ML_DSA_65_PUBLIC_KEY);
    assert_eq!(ml_dsa["s"], ML_DSA_65_SIGNATURE);
    assert_eq!(ml_dsa["sWithContext"], ML_DSA_65_SIGNATURE_WITH_CONTEXT);
    let composite = case("id-MLDSA65-Ed25519-SHA512");
    assert_eq!(composite["pk"], COMPOSITE_PUBLIC_KEY);
    assert_eq!(composite["s"], COMPOSITE_SIGNATURE);
}

#[test]
fn a_verifier_that_accepts_or_refuses_everything_fails() {
    for answer in &KNOWN_ANSWERS {
        assert!(
            !passes(answer, |_, _, _, _| true),
            "{}",
            answer.alg.as_str()
        );
        assert!(
            !passes(answer, |_, _, _, _| false),
            "{}",
            answer.alg.as_str()
        );
    }
}

/// A backend that ignored the FIPS 204 context would accept the Appendix E
/// signature made with a context; the ML-DSA-65 self-test catches it.
#[test]
fn a_verifier_that_ignores_the_ml_dsa_context_fails() {
    fn ignores_context(alg: SignatureAlg, key: &[u8], signature: &[u8], message: &[u8]) -> bool {
        let with_context = canonical_b64decode(ML_DSA_65_SIGNATURE_WITH_CONTEXT).expect("b64");
        signature == with_context.as_slice() || verify_raw(alg, key, signature, message)
    }
    assert!(!passes(&KNOWN_ANSWERS[1], ignores_context));
    assert!(passes(&KNOWN_ANSWERS[0], ignores_context));
}

/// A composite verifier that checked only one component fails the mutated case
/// for the other component.
#[test]
fn a_composite_verifier_that_checks_one_component_fails() {
    fn first_component_only(_: SignatureAlg, key: &[u8], signature: &[u8], message: &[u8]) -> bool {
        let representative =
            super::super::composite_message_representative(message, b"").expect("M'");
        super::super::verify_ml_dsa_65(
            &key[..1952],
            &signature[..3309],
            &representative,
            super::super::COMPOSITE_LABEL,
        )
    }
    fn second_component_only(
        _: SignatureAlg,
        key: &[u8],
        signature: &[u8],
        message: &[u8],
    ) -> bool {
        let representative =
            super::super::composite_message_representative(message, b"").expect("M'");
        super::super::verify_ed25519(&key[1952..], &signature[3309..], &representative)
    }
    let composite = &KNOWN_ANSWERS[2];
    assert!(!passes(composite, first_component_only));
    assert!(!passes(composite, second_component_only));
}

#[test]
fn malformed_cases_fail_closed() {
    let valid = KNOWN_ANSWERS[0];
    let cases = [
        KnownAnswer {
            public_key: "not base64",
            ..valid
        },
        KnownAnswer {
            valid: "not base64",
            ..valid
        },
        KnownAnswer {
            // Another 32-byte value in place of the RFC 8032 public key.
            public_key: "////////////////////////////////////////////8=",
            ..valid
        },
        KnownAnswer {
            rejected: &[Rejected::FlipBit(64)],
            ..valid
        },
        KnownAnswer {
            rejected: &[Rejected::Other("not base64")],
            ..valid
        },
        KnownAnswer {
            message: b"another message",
            ..valid
        },
        KnownAnswer {
            alg: SignatureAlg::MlDsa65,
            ..valid
        },
    ];
    for case in &cases {
        assert!(!passes(case, verify_raw), "{case:?}");
    }
}
