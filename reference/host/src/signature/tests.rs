//! Check the verifier against conformance/vectors/signed-request-vectors.json.

use std::collections::BTreeSet;

use axum::http::{HeaderMap, HeaderName, HeaderValue};
use serde_json::Value;

use super::*;

fn vectors() -> Value {
    serde_json::from_str(include_str!(
        "../../../../conformance/vectors/signed-request-vectors.json"
    ))
    .expect("vectors parse")
}

fn registered(document: &Value) -> Vec<RegisteredKey> {
    document["keys"]
        .as_array()
        .expect("keys")
        .iter()
        .filter(|key| key["registered"] == true)
        .map(|key| RegisteredKey {
            principal: key["principal"].as_str().expect("principal").to_owned(),
            alg: SignatureAlg::parse(key["alg"].as_str().expect("alg")).expect("known alg"),
            public_key: canonical_b64decode(key["public_key_b64"].as_str().expect("key"))
                .expect("canonical key"),
            not_after: None,
        })
        .collect()
}

fn header_map(pairs: &Value) -> HeaderMap {
    let mut headers = HeaderMap::new();
    for pair in pairs.as_array().expect("headers") {
        headers.append(
            HeaderName::from_bytes(pair[0].as_str().expect("name").as_bytes()).expect("name"),
            HeaderValue::from_str(pair[1].as_str().expect("value")).expect("value"),
        );
    }
    headers
}

/// Outcome as (valid, status, code, reason, principal), mirroring the vector file.
fn evaluate(
    document: &Value,
    keys: &[RegisteredKey],
    case: &Value,
) -> (
    bool,
    Option<u16>,
    Option<&'static str>,
    &'static str,
    Option<String>,
) {
    let host = &document["host"];
    let seen: BTreeSet<(String, String)> = host["seen_nonces"]
        .as_array()
        .expect("seen")
        .iter()
        .map(|item| {
            (
                item["key_id"].as_str().expect("key").to_owned(),
                item["nonce"].as_str().expect("nonce").to_owned(),
            )
        })
        .collect();
    let request = &case["request"];
    let headers = header_map(&request["headers"]);
    let signed = match classify(&headers) {
        HeaderOutcome::Unsigned => {
            return (
                false,
                Some(401),
                Some("authentication_required"),
                "unsigned",
                None,
            );
        }
        HeaderOutcome::Ambiguous => {
            return (
                false,
                Some(400),
                Some("ambiguous_credentials"),
                "both_schemes",
                None,
            );
        }
        HeaderOutcome::Malformed => {
            return (
                false,
                Some(400),
                Some("invalid_signature_headers"),
                "malformed",
                None,
            );
        }
        HeaderOutcome::Signed(signed) => signed,
    };
    let verifier = Verifier {
        origin: host["canonical_origin"].as_str().expect("origin"),
        world: host["world"].as_str().expect("world"),
        keys,
    };
    let result = verifier.verify(
        &signed,
        request["method"].as_str().expect("method"),
        request["target"].as_str().expect("target"),
        request["body_utf8"].as_str().expect("body").as_bytes(),
        host["now_unix"].as_i64().expect("now"),
    );
    let unauthorized = |reason| {
        (
            false,
            Some(401),
            Some("authentication_required"),
            reason,
            None,
        )
    };
    match result {
        Err(Failure::UnknownKey) => unauthorized("unknown_key"),
        Err(Failure::AlgMismatch) => unauthorized("alg_mismatch"),
        Err(Failure::KeyExpired) => unauthorized("key_expired"),
        Err(Failure::TimestampSkew) => unauthorized("timestamp_skew"),
        Err(Failure::SignatureInvalid) => unauthorized("signature_invalid"),
        Ok(_) if seen.contains(&(signed.key_id.clone(), signed.nonce.clone())) => {
            unauthorized("nonce_replayed")
        }
        Ok(key) => (true, None, None, "", Some(key.principal.clone())),
    }
}

#[test]
fn every_vector_case_matches_the_expected_outcome() {
    let document = vectors();
    assert_eq!(document["format"], "agentciv-signed-request-vectors/0.1");
    let keys = registered(&document);
    let cases = document["cases"].as_array().expect("cases");
    assert!(cases.len() >= 20);
    for case in cases {
        let id = case["id"].as_str().expect("id");
        let expected = &case["expected"];
        let (valid, status, code, reason, principal) = evaluate(&document, &keys, case);
        assert_eq!(Some(valid), expected["valid"].as_bool(), "{id}");
        if valid {
            assert_eq!(principal.as_deref(), expected["principal"].as_str(), "{id}");
            continue;
        }
        assert_eq!(status.map(u64::from), expected["status"].as_u64(), "{id}");
        assert_eq!(code, expected["code"].as_str(), "{id}");
        let expected_reason = expected["reason"].as_str().expect("reason");
        if reason == "malformed" {
            assert!(
                matches!(
                    expected_reason,
                    "missing_or_repeated" | "malformed_value" | "malformed_signature"
                ),
                "{id}: {expected_reason}"
            );
        } else {
            assert_eq!(reason, expected_reason, "{id}");
        }
    }
}

#[test]
fn host_preimage_matches_the_vectors_byte_for_byte() {
    let document = vectors();
    let host = &document["host"];
    for case in document["cases"].as_array().expect("cases") {
        let Some(expected) = case["host_preimage_utf8"].as_str() else {
            continue;
        };
        let request = &case["request"];
        let headers = header_map(&request["headers"]);
        let HeaderOutcome::Signed(signed) = classify(&headers) else {
            panic!("{} should parse", case["id"]);
        };
        let body = request["body_utf8"].as_str().expect("body");
        let built = preimage(
            request["method"].as_str().expect("method"),
            host["canonical_origin"].as_str().expect("origin"),
            host["world"].as_str().expect("world"),
            request["target"].as_str().expect("target"),
            &signed.key_id,
            signed.alg.as_str(),
            &signed.ts,
            &signed.nonce,
            &hex(&Sha256::digest(body.as_bytes())),
        );
        assert_eq!(String::from_utf8(built).expect("utf8"), expected);
    }
}

#[test]
fn key_ids_and_public_keys_match_the_vectors() {
    let document = vectors();
    for key in document["keys"].as_array().expect("keys") {
        let alg = SignatureAlg::parse(key["alg"].as_str().expect("alg")).expect("alg");
        let public_key =
            canonical_b64decode(key["public_key_b64"].as_str().expect("key")).expect("canonical");
        assert!(public_key_is_valid(alg, &public_key));
        assert_eq!(
            key_id(alg, &public_key),
            key["key_id"].as_str().expect("id")
        );
        assert_eq!(
            b64_encode(&public_key),
            key["public_key_b64"].as_str().unwrap()
        );
    }
}

#[test]
fn invalid_public_keys_are_refused() {
    assert!(!public_key_is_valid(SignatureAlg::Ed25519, &[0; 31]));
    assert!(!public_key_is_valid(SignatureAlg::MlDsa65, &[0; 1951]));
    // y = 2 is not the encoding of a point on the Ed25519 curve.
    let mut off_curve = [0u8; 32];
    off_curve[0] = 2;
    assert!(!public_key_is_valid(SignatureAlg::Ed25519, &off_curve));
}

#[test]
fn raw_verification_refuses_wrong_lengths() {
    assert!(!verify_raw(SignatureAlg::Ed25519, &[0; 31], &[0; 64], b""));
    assert!(!verify_raw(SignatureAlg::Ed25519, &[0; 32], &[0; 63], b""));
    let mut off_curve = [0u8; 32];
    off_curve[0] = 2;
    assert!(!verify_raw(
        SignatureAlg::Ed25519,
        &off_curve,
        &[0; 64],
        b""
    ));
    assert!(!verify_raw(
        SignatureAlg::MlDsa65,
        &[0; 1951],
        &[0; 3309],
        b""
    ));
    assert!(!verify_raw(
        SignatureAlg::MlDsa65,
        &[0; 1952],
        &[0; 3308],
        b""
    ));
}

#[test]
fn header_grammar_edges() {
    let mut headers = HeaderMap::new();
    let base = [
        ("x-agentciv-key-id", "a".repeat(64)),
        ("x-agentciv-alg", "ed25519".to_owned()),
        ("x-agentciv-ts", "1795910400".to_owned()),
        ("x-agentciv-nonce", "b".repeat(32)),
        ("x-agentciv-sig", b64_encode(&[7; 64])),
    ];
    for (name, value) in &base {
        headers.insert(*name, HeaderValue::from_str(value).unwrap());
    }
    assert!(matches!(classify(&headers), HeaderOutcome::Signed(_)));
    for (name, bad) in [
        ("x-agentciv-ts", "01"),
        ("x-agentciv-ts", "1000000000000"),
        ("x-agentciv-ts", "-1"),
        ("x-agentciv-key-id", "A"),
        ("x-agentciv-nonce", "B"),
        ("x-agentciv-alg", "ED25519"),
    ] {
        let mut changed = headers.clone();
        changed.insert(name, HeaderValue::from_static(bad));
        assert_eq!(
            classify(&changed),
            HeaderOutcome::Malformed,
            "{name}: {bad}"
        );
    }
    let mut zero = headers.clone();
    zero.insert("x-agentciv-ts", HeaderValue::from_static("0"));
    assert!(matches!(classify(&zero), HeaderOutcome::Signed(_)));
    let mut opaque = headers.clone();
    opaque.insert(
        "x-agentciv-nonce",
        HeaderValue::from_bytes(b"\xff").unwrap(),
    );
    assert_eq!(classify(&opaque), HeaderOutcome::Malformed);
}

#[test]
fn base64_is_canonical_only() {
    assert_eq!(canonical_b64decode("Zm9v").unwrap(), b"foo");
    assert_eq!(canonical_b64decode("Zm8=").unwrap(), b"fo");
    for bad in ["", "Zg", "Zh==", "Zg=", "Z===", "Zm9-", "Zm9v\n"] {
        assert!(canonical_b64decode(bad).is_none(), "{bad}");
    }
}

#[test]
fn not_after_accepts_only_the_strict_utc_form() {
    assert_eq!(parse_not_after("1970-01-01T00:00:00Z"), Some(0));
    assert_eq!(parse_not_after("2000-03-01T00:00:00Z"), Some(951_868_800));
    assert_eq!(parse_not_after("2024-02-29T23:59:59Z"), Some(1_709_251_199));
    assert_eq!(parse_not_after("2027-01-01T00:00:00Z"), Some(1_798_761_600));
    assert_eq!(
        parse_not_after("9999-12-31T23:59:59Z"),
        Some(253_402_300_799)
    );
    for refused in [
        "",
        "1969-12-31T23:59:59Z",
        "2023-02-29T00:00:00Z",
        "2100-02-29T00:00:00Z",
        "2027-13-01T00:00:00Z",
        "2027-00-01T00:00:00Z",
        "2027-04-31T00:00:00Z",
        "2027-01-00T00:00:00Z",
        "2027-01-01T24:00:00Z",
        "2027-01-01T00:60:00Z",
        "2016-12-31T23:59:60Z",
        "2027-01-01t00:00:00Z",
        "2027-01-01T00:00:00z",
        "2027-01-01 00:00:00Z",
        "2027-01-01T00:00:00+00:00",
        "2027-01-01T00:00:00.5Z",
        "2027-01-01T00:00:00",
        "2027/01/01T00:00:00Z",
        "+027-01-01T00:00:00Z",
        "2027-01-01T00:00:0\u{0661}Z",
    ] {
        assert_eq!(parse_not_after(refused), None, "{refused}");
    }
}

#[test]
fn an_expired_key_fails_like_any_other_key() {
    let document = vectors();
    let mut keys = registered(&document);
    let now = document["host"]["now_unix"].as_i64().expect("now");
    let case = document["cases"]
        .as_array()
        .expect("cases")
        .iter()
        .find(|case| case["expected"]["valid"] == true)
        .expect("accepted case");
    let HeaderOutcome::Signed(signed) = classify(&header_map(&case["request"]["headers"])) else {
        panic!("signed headers");
    };
    let index = keys
        .iter()
        .position(|key| key.key_id() == signed.key_id)
        .expect("registered key");
    let check = |keys: &[RegisteredKey]| {
        Verifier {
            origin: document["host"]["canonical_origin"]
                .as_str()
                .expect("origin"),
            world: document["host"]["world"].as_str().expect("world"),
            keys,
        }
        .verify(
            &signed,
            case["request"]["method"].as_str().expect("method"),
            case["request"]["target"].as_str().expect("target"),
            case["request"]["body_utf8"]
                .as_str()
                .expect("body")
                .as_bytes(),
            now,
        )
        .map(|key| key.principal.clone())
    };
    keys[index].not_after = Some(now);
    assert!(check(&keys).is_ok(), "the last second is still accepted");
    keys[index].not_after = Some(now - 1);
    assert_eq!(check(&keys), Err(Failure::KeyExpired));
}

fn archive_vectors() -> Value {
    serde_json::from_str(include_str!(
        "../../../../conformance/vectors/archive-seal-crypto-vectors.json"
    ))
    .expect("archive vectors parse")
}

/// The RFC 10073 Appendix E known-answer test for `id-MLDSA65-Ed25519-SHA512`,
/// stored with the archive seal vectors, verifies with this host's composite code:
/// `s` with an empty application context and `sWithContext` with `ctx`, and
/// neither under the other context.
#[test]
fn rfc10073_appendix_e_verifies_with_the_host_composite() {
    let document = archive_vectors();
    let appendix = &document["rfc10073_appendix_e"];
    let decode = |value: &Value| canonical_b64decode(value.as_str().expect("b64")).expect("b64");
    let message = decode(&appendix["m"]);
    let ctx = decode(&appendix["ctx"]);
    let test = appendix["tests"]
        .as_array()
        .expect("tests")
        .iter()
        .find(|test| test["tcId"] == "id-MLDSA65-Ed25519-SHA512")
        .expect("composite test");
    let public_key = decode(&test["pk"]);
    let plain = decode(&test["s"]);
    let with_context = decode(&test["sWithContext"]);
    assert!(public_key_is_valid(
        SignatureAlg::Ed25519MlDsa65,
        &public_key
    ));
    assert!(verify_composite(&public_key, &plain, &message, b""));
    assert!(verify_raw(
        SignatureAlg::Ed25519MlDsa65,
        &public_key,
        &plain,
        &message
    ));
    assert!(verify_composite(&public_key, &with_context, &message, &ctx));
    assert!(!verify_composite(&public_key, &plain, &message, &ctx));
    assert!(!verify_composite(&public_key, &with_context, &message, b""));
    let mut tampered = plain.clone();
    tampered[3309] ^= 1;
    assert!(!verify_composite(&public_key, &tampered, &message, b""));
}

#[test]
fn composite_framing_and_lengths() {
    let representative = composite_message_representative(b"m", b"").expect("representative");
    assert!(
        representative
            .starts_with(b"CompositeAlgorithmSignatures2025COMPSIG-MLDSA65-Ed25519-SHA512\0")
    );
    assert_eq!(representative.len(), 32 + 30 + 1 + 64);
    assert!(composite_message_representative(b"m", &[0; 256]).is_none());
    assert!(composite_message_representative(b"m", &[0; 255]).is_some());
    assert!(!verify_composite(&[0; 1984], &[0; 3373], b"", &[0; 256]));
    assert!(!verify_composite(&[0; 1983], &[0; 3373], b"", b""));
    assert!(!verify_composite(&[0; 1984], &[0; 3372], b"", b""));
    assert!(!public_key_is_valid(
        SignatureAlg::Ed25519MlDsa65,
        &[0; 1983]
    ));
    // A valid ML-DSA-65 half with an Ed25519 half that is not a curve point.
    let document = vectors();
    let hybrid = document["keys"]
        .as_array()
        .expect("keys")
        .iter()
        .find(|key| key["alg"] == "ed25519+ml-dsa-65")
        .expect("hybrid key");
    let mut public_key =
        canonical_b64decode(hybrid["public_key_b64"].as_str().expect("key")).expect("key");
    assert!(public_key_is_valid(
        SignatureAlg::Ed25519MlDsa65,
        &public_key
    ));
    let mut off_curve = [0u8; 32];
    off_curve[0] = 2;
    public_key[1952..].copy_from_slice(&off_curve);
    assert!(!public_key_is_valid(
        SignatureAlg::Ed25519MlDsa65,
        &public_key
    ));
    assert_eq!(
        SignatureAlg::parse("ed25519+ml-dsa-65"),
        Some(SignatureAlg::Ed25519MlDsa65)
    );
    assert_eq!(SignatureAlg::parse("ml-dsa-65+ed25519"), None);
    for alg in SignatureAlg::ALL {
        assert_eq!(SignatureAlg::parse(alg.as_str()), Some(alg));
    }
}

/// The vectors cover each composite defect: one component invalid, swapped
/// order, wrong context or label, truncation, and stripped components.
#[test]
fn composite_vectors_cover_component_order_context_and_stripping() {
    let document = vectors();
    let ids: BTreeSet<&str> = document["cases"]
        .as_array()
        .expect("cases")
        .iter()
        .filter_map(|case| case["id"].as_str())
        .collect();
    for id in [
        "ed25519+ml-dsa-65.submit.valid",
        "ed25519+ml-dsa-65.submit.ml_dsa_component_invalid",
        "ed25519+ml-dsa-65.submit.ed25519_component_invalid",
        "ed25519+ml-dsa-65.submit.components_swapped",
        "ed25519+ml-dsa-65.submit.ml_dsa_empty_context",
        "ed25519+ml-dsa-65.submit.wrong_label",
        "ed25519+ml-dsa-65.submit.application_context",
        "ed25519+ml-dsa-65.submit.truncated",
        "ed25519+ml-dsa-65.submit.ml_dsa_component_as_ml_dsa_65",
        "ed25519+ml-dsa-65.submit.ml_dsa_component_standalone_key",
        "ed25519+ml-dsa-65.submit.ed25519_component_standalone_key",
        "alg_confusion.ed25519_key_id_with_hybrid",
    ] {
        assert!(ids.contains(id), "{id}");
    }
}
