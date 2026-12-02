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
