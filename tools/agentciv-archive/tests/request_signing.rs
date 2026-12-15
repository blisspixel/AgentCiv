//! The request signer against `conformance/vectors/signed-request-vectors.json`, and its
//! input checks.

#[cfg(feature = "pq-seal")]
use agentciv_archive::issue::MlDsaRandomness;
use agentciv_archive::issue::SealKey;
#[cfg(feature = "pq-seal")]
use agentciv_archive::request_signing::sign_request_using;
use agentciv_archive::request_signing::{
    HEADER_ALG, HEADER_KEY_ID, HEADER_NONCE, HEADER_SIG, HEADER_TS, RECOMMENDED_REQUEST_ALGORITHM,
    REQUEST_PREIMAGE_DOMAIN, RequestPreimage, RequestSignError, SignedRequestHeaders,
    UnsignedRequest, body_sha256_hex, fresh_nonce, is_canonical_origin, is_request_algorithm,
    is_request_target, sign_request, sign_request_with, split_url,
};
#[cfg(feature = "pq-seal")]
use agentciv_archive::{DefaultSealVerifier, SealVerifier};
use agentciv_archive::{SealAlgorithm, compute_key_id, decode_base64_canonical};
use serde_json::Value;

const VECTORS: &str = include_str!("../../../conformance/vectors/signed-request-vectors.json");
const CREATED_AT: &str = "2026-12-01T00:00:00Z";
const NONCE: &str = "0123456789abcdef0123456789abcdef";
const KEY_ID: &str = "694f66b32f6bc681b7de5c8f800b19d0c7156cb21c2472243883313c97d79b29";

fn vectors() -> Value {
    serde_json::from_str(VECTORS).expect("vectors parse")
}

fn unhex(text: &str) -> Vec<u8> {
    (0..text.len())
        .step_by(2)
        .map(|index| u8::from_str_radix(&text[index..index + 2], 16).expect("hex"))
        .collect()
}

fn alg_of(tag: &str) -> Option<SealAlgorithm> {
    SealAlgorithm::ALL
        .into_iter()
        .find(|alg| alg.as_str() == tag)
}

fn text<'a>(value: &'a Value, name: &str) -> &'a str {
    value[name].as_str().expect(name)
}

/// Each sent header value when the request carries that header exactly once.
fn sent(case: &Value, name: &str) -> Option<String> {
    let values: Vec<&str> = case["request"]["headers"]
        .as_array()
        .expect("headers")
        .iter()
        .filter(|pair| pair[0].as_str().expect("name").eq_ignore_ascii_case(name))
        .map(|pair| pair[1].as_str().expect("value"))
        .collect();
    match values.as_slice() {
        [value] => Some((*value).to_owned()),
        _ => None,
    }
}

#[test]
fn every_vector_preimage_and_header_set_is_reproduced_byte_for_byte() {
    let document = vectors();
    let origin = text(&document["host"], "canonical_origin");
    let keys = document["keys"].as_array().expect("keys");
    let mut assembled = 0;
    let mut matched_sent = 0;
    for case in document["cases"].as_array().expect("cases") {
        let id = text(case, "id");
        let signer = &case["signer"];
        let body = text(signer, "body_utf8").as_bytes();
        assert_eq!(
            body_sha256_hex(body),
            text(signer, "raw_body_sha256"),
            "{id}"
        );
        let preimage = RequestPreimage {
            method: text(signer, "method"),
            origin,
            world: text(signer, "world"),
            target: text(signer, "target"),
            key_id: text(signer, "key_id"),
            alg: text(signer, "alg"),
            ts: text(signer, "ts"),
            nonce: text(signer, "nonce"),
            body_sha256: text(signer, "raw_body_sha256"),
        }
        .to_bytes();
        assert_eq!(
            preimage,
            text(signer, "signed_preimage_utf8").as_bytes(),
            "{id}"
        );
        assert!(preimage.starts_with(REQUEST_PREIMAGE_DOMAIN.as_bytes()));

        let key = keys
            .iter()
            .find(|key| key["name"] == signer["key"])
            .expect("signer key is listed");
        let public = decode_base64_canonical(text(key, "public_key_b64")).expect("public key");
        let key_alg = alg_of(text(key, "alg")).expect("key alg");
        assert_eq!(
            compute_key_id(key_alg, &public),
            text(key, "key_id"),
            "{id}"
        );

        // Assemble the headers with the signer's recorded signature: every field and the
        // preimage must come out exactly as recorded.
        let Some(alg) = alg_of(text(signer, "alg")).filter(|alg| is_request_algorithm(*alg)) else {
            continue;
        };
        let recorded = decode_base64_canonical(text(signer, "signature_b64")).expect("sig");
        let request = UnsignedRequest {
            method: text(signer, "method"),
            origin,
            world: text(signer, "world"),
            target: text(signer, "target"),
            body,
        };
        let ts: i64 = text(signer, "ts").parse().expect("ts");
        let assemble = |signature: Vec<u8>| {
            sign_request_with(
                &request,
                alg,
                text(signer, "key_id"),
                ts,
                text(signer, "nonce"),
                |_| Ok(signature),
            )
        };
        if recorded.len() != alg.signature_len() {
            // A constructed negative whose signature does not fit its tag.
            assert_eq!(
                assemble(recorded).map(|_| ()),
                Err(RequestSignError::SigningFailed),
                "{id}"
            );
            continue;
        }
        let (headers, signed) = sign_request_with(
            &request,
            alg,
            text(signer, "key_id"),
            ts,
            text(signer, "nonce"),
            |_| Ok(recorded.clone()),
        )
        .expect(id);
        assert_eq!(signed, preimage, "{id}");
        assert_eq!(headers.signature_b64, text(signer, "signature_b64"), "{id}");
        assembled += 1;
        let request_headers = [
            HEADER_KEY_ID,
            HEADER_ALG,
            HEADER_TS,
            HEADER_NONCE,
            HEADER_SIG,
        ]
        .map(|name| sent(case, name));
        let ours = headers.pairs().map(|(_, value)| Some(value.to_owned()));
        if request_headers == ours {
            matched_sent += 1;
        }
    }
    assert!(assembled >= 30, "assembled {assembled}");
    assert!(matched_sent >= 10, "matched {matched_sent}");
}

#[test]
fn ed25519_vector_signatures_are_reproduced_from_the_published_seeds() {
    let document = vectors();
    let origin = text(&document["host"], "canonical_origin");
    let keys = document["keys"].as_array().expect("keys");
    let mut reproduced = 0;
    for case in document["cases"].as_array().expect("cases") {
        let signer = &case["signer"];
        let key = keys
            .iter()
            .find(|key| key["name"] == signer["key"])
            .expect("key");
        if key["alg"] != "ed25519"
            || signer["alg"] != "ed25519"
            || signer["key_id"] != key["key_id"]
        {
            continue;
        }
        let seal_key = SealKey::from_private_key(
            SealAlgorithm::Ed25519,
            &unhex(text(key, "seed_hex")),
            CREATED_AT,
        )
        .expect("key");
        let request = UnsignedRequest {
            method: text(signer, "method"),
            origin,
            world: text(signer, "world"),
            target: text(signer, "target"),
            body: text(signer, "body_utf8").as_bytes(),
        };
        let headers = sign_request(
            &seal_key,
            &request,
            text(signer, "ts").parse().expect("ts"),
            text(signer, "nonce"),
        )
        .expect("signs");
        assert_eq!(
            headers.signature_b64,
            text(signer, "signature_b64"),
            "{}",
            text(case, "id")
        );
        reproduced += 1;
    }
    assert!(reproduced >= 10, "reproduced {reproduced}");
}

/// ML-DSA-65 signing is hedged, and the recorded ML-DSA-65 signatures came from a hedged
/// signer, so they cannot be reproduced. Each signature this signer makes from the published
/// seeds must instead verify over the recorded preimage, under the recorded public key.
#[cfg(feature = "pq-seal")]
#[test]
fn post_quantum_vector_keys_sign_preimages_that_verify() {
    let document = vectors();
    let origin = text(&document["host"], "canonical_origin");
    let keys = document["keys"].as_array().expect("keys");
    let mut checked = 0;
    for case in document["cases"].as_array().expect("cases") {
        let signer = &case["signer"];
        let key = keys
            .iter()
            .find(|key| key["name"] == signer["key"])
            .expect("key");
        let alg = alg_of(text(key, "alg")).expect("alg");
        if alg == SealAlgorithm::Ed25519
            || signer["alg"] != key["alg"]
            || signer["key_id"] != key["key_id"]
        {
            continue;
        }
        let seal_key =
            SealKey::from_private_key(alg, &unhex(text(key, "seed_hex")), CREATED_AT).expect("key");
        assert_eq!(seal_key.key_id(), text(key, "key_id"));
        let request = UnsignedRequest {
            method: text(signer, "method"),
            origin,
            world: text(signer, "world"),
            target: text(signer, "target"),
            body: text(signer, "body_utf8").as_bytes(),
        };
        let ts = text(signer, "ts").parse().expect("ts");
        for randomness in [MlDsaRandomness::Hedged, MlDsaRandomness::ZeroForTestVectors] {
            let headers =
                sign_request_using(&seal_key, &request, ts, text(signer, "nonce"), randomness)
                    .expect("signs");
            let signature = decode_base64_canonical(&headers.signature_b64).expect("sig");
            assert_eq!(signature.len(), alg.signature_len());
            assert_eq!(
                DefaultSealVerifier.verify(
                    alg,
                    seal_key.pubkey(),
                    text(signer, "signed_preimage_utf8").as_bytes(),
                    &signature
                ),
                Ok(())
            );
            assert_eq!(headers.key_id, text(signer, "key_id"));
            assert_eq!(headers.alg, text(signer, "alg"));
        }
        checked += 1;
    }
    assert!(checked >= 10, "checked {checked}");
}

#[cfg(feature = "pq-seal")]
#[test]
fn slh_dsa_is_refused_and_a_composite_key_signs() {
    let key = SealKey::generate(SealAlgorithm::SlhDsaSha2_128s, CREATED_AT).expect("key");
    assert_eq!(
        sign_request(&key, &request(b""), 1, NONCE),
        Err(RequestSignError::UnsupportedAlgorithm)
    );
    let composite = SealKey::generate(RECOMMENDED_REQUEST_ALGORITHM, CREATED_AT).expect("key");
    let headers = sign_request(&composite, &request(b"{}"), 1_795_910_400, NONCE).expect("signs");
    assert_eq!(headers.alg, "ed25519+ml-dsa-65");
    assert_eq!(headers.signature_b64.len(), 4500);
}

#[test]
fn the_composite_is_the_recommended_default() {
    assert_eq!(RECOMMENDED_REQUEST_ALGORITHM, SealAlgorithm::Ed25519MlDsa65);
    assert_eq!(
        RECOMMENDED_REQUEST_ALGORITHM,
        agentciv_archive::RECOMMENDED_ALGORITHM
    );
    assert!(!is_request_algorithm(SealAlgorithm::SlhDsaSha2_128s));
}

fn request(body: &[u8]) -> UnsignedRequest<'_> {
    UnsignedRequest {
        method: "POST",
        origin: "http://127.0.0.1:8080",
        world: "civ:local",
        target: "/submit",
        body,
    }
}

fn ed25519_key() -> SealKey {
    SealKey::from_private_key(SealAlgorithm::Ed25519, &[7; 32], CREATED_AT).expect("key")
}

#[test]
fn ed25519_signing_works_in_every_build_and_verifies() {
    let key = ed25519_key();
    let headers = sign_request(&key, &request(b"{}"), 1_795_910_400, NONCE).expect("signs");
    assert_eq!(headers.key_id, key.key_id());
    assert_eq!(headers.ts, "1795910400");
    assert_eq!(headers.nonce, NONCE);
    let names: Vec<&str> = headers.pairs().iter().map(|(name, _)| *name).collect();
    assert_eq!(
        names,
        [
            "X-AgentCiv-Key-Id",
            "X-AgentCiv-Alg",
            "X-AgentCiv-Ts",
            "X-AgentCiv-Nonce",
            "X-AgentCiv-Sig"
        ]
    );
    let again = sign_request(&key, &request(b"{}"), 1_795_910_400, NONCE).expect("signs");
    assert_eq!(headers, again, "Ed25519 is deterministic");
    let other = sign_request(&key, &request(b"{ }"), 1_795_910_400, NONCE).expect("signs");
    assert_ne!(headers.signature_b64, other.signature_b64);
}

fn refused(request: &UnsignedRequest<'_>, key_id: &str, ts: i64, nonce: &str) -> RequestSignError {
    sign_request_with(request, SealAlgorithm::Ed25519, key_id, ts, nonce, |_| {
        Ok(vec![0; 64])
    })
    .expect_err("refused")
}

#[test]
fn malformed_inputs_are_refused_before_signing() {
    let base = request(b"");
    let with = |change: &dyn Fn(&mut UnsignedRequest<'_>)| {
        let mut changed = base;
        change(&mut changed);
        refused(&changed, KEY_ID, 1, NONCE)
    };
    for method in ["", "get", "PO ST", "VERYLONGMETHODNAME", "GET\n"] {
        assert_eq!(
            with(&|request| request.method = method),
            RequestSignError::InvalidMethod,
            "{method:?}"
        );
    }
    for origin in [
        "http://127.0.0.1:8080/",
        "HTTP://example.org",
        "ftp://example.org",
        "https://example.org:443",
    ] {
        assert_eq!(
            with(&|request| request.origin = origin),
            RequestSignError::InvalidOrigin,
            "{origin}"
        );
    }
    for world in ["", "civ:a\nb", "civ:\r"] {
        assert_eq!(
            with(&|request| request.world = world),
            RequestSignError::InvalidWorld,
            "{world:?}"
        );
    }
    let long_world = "w".repeat(1025);
    let long = UnsignedRequest {
        world: &long_world,
        ..base
    };
    assert_eq!(
        refused(&long, KEY_ID, 1, NONCE),
        RequestSignError::InvalidWorld
    );
    for target in ["submit", "/a b", "/x#y", "/caf\u{e9}", ""] {
        assert_eq!(
            with(&|request| request.target = target),
            RequestSignError::InvalidTarget,
            "{target:?}"
        );
    }
    assert_eq!(
        refused(&base, "ABC", 1, NONCE),
        RequestSignError::InvalidKeyId
    );
    assert_eq!(
        refused(&base, &KEY_ID.to_ascii_uppercase(), 1, NONCE),
        RequestSignError::InvalidKeyId
    );
    for ts in [-1, 1_000_000_000_000] {
        assert_eq!(
            refused(&base, KEY_ID, ts, NONCE),
            RequestSignError::InvalidTimestamp
        );
    }
    for nonce in [
        "",
        "0123",
        &NONCE.to_ascii_uppercase(),
        &format!("{NONCE}00"),
    ] {
        assert_eq!(
            refused(&base, KEY_ID, 1, nonce),
            RequestSignError::InvalidNonce
        );
    }
    assert_eq!(
        sign_request_with(
            &base,
            SealAlgorithm::SlhDsaSha2_128s,
            KEY_ID,
            1,
            NONCE,
            |_| Ok(vec![])
        )
        .expect_err("refused"),
        RequestSignError::UnsupportedAlgorithm
    );
}

#[test]
fn a_signer_that_fails_or_returns_the_wrong_length_yields_no_headers() {
    let base = request(b"");
    for length in [0, 63, 65, 3309] {
        assert_eq!(
            sign_request_with(&base, SealAlgorithm::Ed25519, KEY_ID, 1, NONCE, |_| Ok(
                vec![0; length]
            )),
            Err(RequestSignError::SigningFailed)
        );
    }
    assert_eq!(
        sign_request_with(&base, SealAlgorithm::Ed25519, KEY_ID, 1, NONCE, |_| Err(
            RequestSignError::RandomnessUnavailable
        )),
        Err(RequestSignError::RandomnessUnavailable)
    );
}

#[test]
fn every_error_has_a_distinct_stable_code() {
    let errors = [
        RequestSignError::InvalidMethod,
        RequestSignError::InvalidUrl,
        RequestSignError::InvalidOrigin,
        RequestSignError::InvalidWorld,
        RequestSignError::InvalidTarget,
        RequestSignError::InvalidTimestamp,
        RequestSignError::InvalidNonce,
        RequestSignError::InvalidKeyId,
        RequestSignError::UnsupportedAlgorithm,
        RequestSignError::SigningFailed,
        RequestSignError::SelfVerificationFailed,
        RequestSignError::RandomnessUnavailable,
    ];
    let codes: std::collections::BTreeSet<String> =
        errors.iter().map(ToString::to_string).collect();
    assert_eq!(codes.len(), errors.len());
    assert!(codes.iter().all(|code| {
        code.bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte == b'_')
    }));
}

#[test]
fn urls_split_into_the_canonical_origin_and_the_target_as_sent() {
    let cases = [
        (
            "http://127.0.0.1:8080/submit",
            "http://127.0.0.1:8080",
            "/submit",
        ),
        (
            "HTTPS://Commons.Example.ORG:443/events?after=cursor-a&limit=10",
            "https://commons.example.org",
            "/events?after=cursor-a&limit=10",
        ),
        ("http://example.org:80", "http://example.org", "/"),
        ("http://example.org?x=1", "http://example.org", "/?x=1"),
        (
            "https://example.org:8443/events?after=a%2Fb",
            "https://example.org:8443",
            "/events?after=a%2Fb",
        ),
        ("http://[::1]:9000/events", "http://[::1]:9000", "/events"),
        ("http://[::1]/events", "http://[::1]", "/events"),
    ];
    for (url, origin, target) in cases {
        assert_eq!(
            split_url(url),
            Ok((origin.to_owned(), target.to_owned())),
            "{url}"
        );
    }
    for url in [
        "example.org/submit",
        "ftp://example.org/",
        "http:///submit",
        "http://user@example.org/",
        "http://example.org/#frag",
        "http://example.org/events?",
        "http://example.org/a b",
        "http://exa_mple.org/",
        "http://example.org:0/",
        "http://example.org:080/",
        "http://example.org:65536/",
        "http://example.org:/",
        "http://example.org./",
        "http://[::1/",
        "http://[]/",
        "http://[::1]x/",
        "http://[g::1]/",
        "http://[:::::]/events",
        "https://example.org:8443:443/events",
        "http://127.0.0.1:8080:80/events",
        "http://[::1]:8080:80/events",
    ] {
        assert_eq!(split_url(url), Err(RequestSignError::InvalidUrl), "{url}");
    }
}

#[test]
fn origin_and_target_predicates_match_the_contract() {
    assert!(is_canonical_origin("https://commons.example.org"));
    assert!(is_canonical_origin("http://127.0.0.1:8080"));
    assert!(is_canonical_origin("http://[::1]:8080"));
    assert!(!is_canonical_origin("http://[::1]8080"));
    assert!(!is_canonical_origin("http://[:::::]"));
    assert!(!is_canonical_origin("https://example.org:8443:443"));
    assert!(!is_canonical_origin("http://example.org:80"));
    assert!(!is_canonical_origin("http://Example.org"));
    assert!(!is_canonical_origin("http://a..b"));
    assert!(is_request_target("/events?after=a&limit=10"));
    assert!(!is_request_target(&format!("/{}", "a".repeat(8192))));
}

#[test]
fn fresh_nonces_are_128_bit_lowercase_hex_and_differ() {
    let first = fresh_nonce().expect("nonce");
    let second = fresh_nonce().expect("nonce");
    assert_eq!(first.len(), 32);
    assert!(
        first
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
    );
    assert_ne!(first, second);
}

#[test]
fn headers_are_plain_data() {
    let headers = SignedRequestHeaders {
        key_id: KEY_ID.to_owned(),
        alg: "ed25519".to_owned(),
        ts: "1".to_owned(),
        nonce: NONCE.to_owned(),
        signature_b64: "AA==".to_owned(),
    };
    assert_eq!(headers.pairs()[4], ("X-AgentCiv-Sig", "AA=="));
    assert_eq!(headers.clone(), headers);
}
