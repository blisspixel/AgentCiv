use std::io::Write;
use std::net::TcpListener;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;

use super::*;
use crate::tests::read_raw;

const VECTORS: &str = include_str!("../../../vectors/signed-request-vectors.json");
const ED_SEED: &str = "9d61b19deffd5a60ba844af492ec2cc44449c5697b326919703bac031cae7f60";
const ML_SEED: &str = "000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f";
/// The composite vector key: ML-DSA-65 seed 0x20..0x3f, then RFC 8032 TEST 2's Ed25519 secret.
const HYBRID_SEED: &str = "202122232425262728292a2b2c2d2e2f303132333435363738393a3b3c3d3e3f4ccd089b28ff96da9db6c346ec114e0f5b8a319f35aba624da8cf6ed4fb8a6fb";

fn vectors() -> Value {
    serde_json::from_str(VECTORS).unwrap()
}

fn seeds() -> SigningSeeds {
    SigningSeeds::from_hex(ED_SEED, Some(ML_SEED)).unwrap()
}

fn world(origin: &str) -> Value {
    json!({
        "protocol_version": "0.1-draft",
        "profile": "http-commons/0.1-draft",
        "type": "world",
        "id": "civ:signed",
        "capabilities": ["events.read", "messages.submit", "auth.signature"],
        "endpoints": {"events": format!("{origin}/events"), "submit": format!("{origin}/submit")},
        "history": {"visibility": "members", "retention_seconds": 86400},
        "authentication": {
            "events": "bearer",
            "submit": "bearer",
            "signature": {
                "preimage": DOMAIN,
                "algorithms": ["ed25519", "ed25519+ml-dsa-65", "ml-dsa-65"],
                "canonical_origin": origin,
                "clock_skew_seconds": 300,
                "nonce_ttl_seconds": 600
            }
        },
        "limits": {"max_payload_bytes": 1024}
    })
}

/// Serve every request with `respond(request headers, request index)` until the test ends.
fn mock(
    respond: impl Fn(&str, usize) -> String + Send + 'static,
) -> (String, Arc<Mutex<Vec<String>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let origin = format!("http://{}", listener.local_addr().unwrap());
    let seen = Arc::new(Mutex::new(Vec::new()));
    let log = Arc::clone(&seen);
    let count = AtomicUsize::new(0);
    thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let (headers, _) = read_raw(&mut stream);
            let index = count.fetch_add(1, Ordering::SeqCst);
            let response = respond(&headers, index);
            log.lock().unwrap().push(headers);
            let _ = stream.write_all(response.as_bytes());
        }
    });
    (origin, seen)
}

fn raw(status: &str, extra: &str, media_type: &str, body: &str) -> String {
    format!(
        "HTTP/1.1 {status}\r\nContent-Type: {media_type}\r\nContent-Length: {}\r\n{extra}Connection: close\r\n\r\n{body}",
        body.len()
    )
}

fn unauthorized(extra: &str) -> String {
    raw(
        "401 Unauthorized",
        extra,
        "application/problem+json",
        r#"{"type":"https://agentciv.io/problems/authentication_required","title":"Authentication required","status":401,"code":"authentication_required"}"#,
    )
}

const BOTH: &str = "Cache-Control: no-store\r\nWWW-Authenticate: Bearer realm=\"a, b\", AgentCiv-Sig realm=\"a\"\r\n";

fn get(origin: &str) -> Response {
    Client::new()
        .get(format!("{origin}/events"))
        .send()
        .unwrap()
}

#[test]
fn seeds_parse_strictly_and_never_print() {
    for bad in ["", "00", &"g".repeat(64), &"0".repeat(63)] {
        assert!(SigningSeeds::from_hex(bad, None).is_err(), "{bad}");
    }
    assert!(SigningSeeds::from_hex(ED_SEED, Some("zz")).is_err());
    assert!(SigningSeeds::from_hex(ED_SEED, Some(ED_SEED)).is_err());
    let seeds = seeds();
    let printed = format!("{seeds:?}");
    assert!(
        !printed.contains(ED_SEED) && !printed.contains(ML_SEED),
        "{printed}"
    );
    let secrets = seeds.secrets();
    assert!(secrets.contains(&ED_SEED.to_owned()));
    assert!(secrets.contains(&ED_SEED.to_ascii_uppercase()));
    assert!(secrets.contains(&ML_SEED.to_owned()));

    let expired = "4ccd089b28ff96da9db6c346ec114e0f5b8a319f35aba624da8cf6ed4fb8a6fb";
    assert!(seeds.clone().with_expired_ed25519(ED_SEED).is_err());
    assert!(seeds.clone().with_expired_ed25519(ML_SEED).is_err());
    assert!(seeds.clone().with_expired_ed25519("zz").is_err());
    let dated = seeds.with_expired_ed25519(expired).unwrap();
    let printed = format!("{dated:?}");
    assert!(!printed.contains(expired), "{printed}");
    assert!(dated.secrets().contains(&expired.to_owned()));
    assert_eq!(
        dated.keys().len(),
        2,
        "the expired key never signs other cases"
    );
    let keys = dated.public_keys();
    assert_eq!(keys[2]["not_after"], EXPIRED_NOT_AFTER);
    assert!(keys[0].get("not_after").is_none());
}

#[test]
fn public_keys_and_key_ids_match_the_published_vectors() {
    let document = vectors();
    let keys = seeds().public_keys();
    for (index, alg) in ["ed25519", "ml-dsa-65"].into_iter().enumerate() {
        assert_eq!(keys[index]["alg"], alg);
        assert_eq!(
            keys[index]["public_key_b64"],
            document["keys"][index]["public_key_b64"]
        );
        assert_eq!(
            seeds().keys()[index].key_id(),
            document["keys"][index]["key_id"].as_str().unwrap()
        );
    }
    let single = SigningSeeds::from_hex(ED_SEED, None).unwrap();
    assert_eq!(single.public_keys().as_array().unwrap().len(), 1);
}

#[test]
fn ed25519_headers_reproduce_the_accepted_vector() {
    let document = vectors();
    let case = document["cases"]
        .as_array()
        .unwrap()
        .iter()
        .find(|case| case["id"] == "ed25519.submit.valid")
        .unwrap();
    let signer = &case["signer"];
    let body = signer["body_utf8"].as_str().unwrap().as_bytes();
    let draft = Draft {
        key: seeds().keys()[0],
        alg: "ed25519",
        method: "POST",
        world: signer["world"].as_str().unwrap(),
        target: signer["target"].as_str().unwrap().to_owned(),
        body,
        ts: signer["ts"].as_str().unwrap().parse().unwrap(),
    };
    let headers = signed_headers(
        document["host"]["canonical_origin"].as_str().unwrap(),
        &draft,
        signer["nonce"].as_str().unwrap().to_owned(),
    )
    .unwrap();
    assert_eq!(headers.value(SIG_HEADER), signer["signature_b64"]);
    assert_eq!(headers.value("X-AgentCiv-Key-Id"), signer["key_id"]);
    assert_eq!(headers.value("X-AgentCiv-Ts"), signer["ts"]);
    assert_eq!(headers.value("missing"), "");
    let ml = Draft {
        key: seeds().keys()[1],
        alg: "ml-dsa-65",
        ..draft
    };
    let signature = signed_headers("https://commons.example.org", &ml, "0".repeat(32)).unwrap();
    assert_eq!(signature.value(SIG_HEADER).len(), 4412);
}

#[test]
fn base64_and_targets_follow_the_contract() {
    for (input, output) in [
        (&b""[..], ""),
        (b"f", "Zg=="),
        (b"fo", "Zm8="),
        (b"foo", "Zm9v"),
        (b"foob", "Zm9vYg=="),
    ] {
        assert_eq!(b64(input), output);
    }
    let url = Url::parse("http://127.0.0.1:1/events?after=a%2Fb&x=1").unwrap();
    assert_eq!(target_of(&url), "/events?after=a%2Fb&x=1");
    let url = Url::parse("http://127.0.0.1:1/submit").unwrap();
    assert_eq!(target_of(&url), "/submit");
}

#[test]
fn discovery_rejects_each_descriptor_defect() {
    let origin = "http://127.0.0.1:9";
    let events = Url::parse(&format!("{origin}/events")).unwrap();
    let submit = Url::parse(&format!("{origin}/submit")).unwrap();
    let keys = seeds().keys();
    let valid = world(origin);
    assert_eq!(
        check_discovery(&valid, &events, &submit, &keys).unwrap(),
        (origin.to_owned(), 300)
    );
    let defects: [(&str, Value); 12] = [
        ("/authentication/events", json!("signature")),
        ("/authentication/signature", json!(null)),
        (
            "/authentication/signature/preimage",
            json!("agentciv-bbs-v1"),
        ),
        ("/authentication/signature/algorithms", json!([])),
        (
            "/authentication/signature/algorithms",
            json!(["ed25519", "rsa"]),
        ),
        ("/authentication/signature/algorithms", json!(["ed25519"])),
        ("/authentication/signature/algorithms", json!("ed25519")),
        (
            "/authentication/signature/canonical_origin",
            json!("http://127.0.0.1:10"),
        ),
        ("/authentication/signature/canonical_origin", json!(1)),
        ("/authentication/signature/clock_skew_seconds", json!(301)),
        ("/authentication/signature/nonce_ttl_seconds", json!(299)),
        ("/id", json!("civ:a\nb")),
    ];
    for (pointer, value) in defects {
        let mut changed = valid.clone();
        *changed.pointer_mut(pointer).unwrap() = value;
        assert!(
            check_discovery(&changed, &events, &submit, &keys).is_err(),
            "{pointer}"
        );
    }
}

#[test]
fn skipped_extension_says_it_was_not_tested() {
    let client = Client::new();
    let url = Url::parse("http://127.0.0.1:9/events").unwrap();
    let party = Party {
        principal: "agent:writer",
        token: "token",
    };
    let mut plain = world("http://127.0.0.1:9");
    plain["capabilities"] = json!(["events.read", "messages.submit"]);
    let advertised = world("http://127.0.0.1:9");
    let seeds = seeds();
    let input = |world, seeds| SignatureInput {
        client: &client,
        world,
        events: &url,
        submit: &url,
        writer: party,
        reader: party,
        seeds,
    };
    for (world, seeds, detail) in [
        (&plain, Some(&seeds), NOT_ADVERTISED),
        (&advertised, None, NO_SEED),
    ] {
        let mut cases = Vec::new();
        run(&input(world, seeds), &mut cases);
        assert_eq!(cases.len(), SIGNATURE_CASES.len());
        assert!(cases.iter().all(|case| {
            case.status == CaseStatus::Skipped
                && !case.required
                && case.detail == detail
                && case.detail.contains("not tested")
        }));
    }
    let mut cases = Vec::new();
    run(
        &input(&world("http://127.0.0.1:10"), Some(&seeds)),
        &mut cases,
    );
    assert_eq!(cases[0].status, CaseStatus::Failed);
    assert!(
        cases[1..]
            .iter()
            .all(|case| case.status == CaseStatus::Skipped && case.required)
    );
}

#[test]
fn unauthorized_responses_need_both_challenges_and_the_shared_problem() {
    let (origin, _) = mock(|_, index| match index {
        0 => raw("200 OK", "", "application/json", "{}"),
        1 => unauthorized("WWW-Authenticate: Bearer, AgentCiv-Sig\r\n"),
        2 => unauthorized("Cache-Control: no-store\r\nWWW-Authenticate: Bearer realm=\"x\"\r\n"),
        3 => unauthorized(
            "Cache-Control: no-store\r\nWWW-Authenticate: Bearer\r\nWWW-Authenticate: AgentCiv-Sig realm=\"x\"\r\n",
        ),
        4 => raw("401 Unauthorized", BOTH, "application/json", "{}"),
        5 => raw(
            "401 Unauthorized",
            BOTH,
            "application/problem+json",
            r#"{"type":"https://agentciv.io/problems/forbidden","title":"No","status":401,"code":"forbidden"}"#,
        ),
        6 => raw("401 Unauthorized", BOTH, "application/problem+json", "{"),
        _ => unauthorized(BOTH),
    });
    for expected in [false, false, false, true, false, false, false, true] {
        assert_eq!(expect_signed_401(get(&origin)).is_ok(), expected);
    }
}

fn lax_run<'a>(client: &'a Client, world: &'a Value, events: &'a Url, submit: &'a Url) -> Run<'a> {
    Run {
        client,
        world_id: "civ:signed",
        origin: events.origin().ascii_serialization(),
        skew: 300,
        events,
        submit,
        writer: Party {
            principal: "agent:writer",
            token: "writer-token",
        },
        reader: Party {
            principal: "agent:reader",
            token: "reader-token",
        },
        keys: seeds().keys(),
        expired: Some(Key::single(Alg::Ed25519, [5; 32])),
        hybrid: seeds().with_hybrid(HYBRID_SEED).unwrap().hybrid(),
        entropy: [1; 32],
        counter: Cell::new(0),
        world,
    }
}

#[test]
fn a_host_that_ignores_signatures_fails_every_case() {
    let (origin, seen) = mock(|headers, _| {
        if headers.starts_with("POST") {
            raw(
                "200 OK",
                "Cache-Control: no-store\r\n",
                "application/json",
                r#"{"status":"recorded"}"#,
            )
        } else {
            raw(
                "200 OK",
                "Cache-Control: no-store\r\n",
                "application/json",
                r#"{"world":"civ:signed","events":[],"next_cursor":"c","has_more":false}"#,
            )
        }
    });
    let client = Client::new();
    let world = world(&origin);
    let events = Url::parse(&format!("{origin}/events")).unwrap();
    let submit = Url::parse(&format!("{origin}/submit")).unwrap();
    let run = lax_run(&client, &world, &events, &submit);
    let mut cases = Vec::new();
    run.cases(&mut cases);
    assert_eq!(cases.len(), SIGNATURE_CASES.len() - 1);
    assert!(
        cases
            .iter()
            .all(|case| case.status != CaseStatus::Passed && case.required),
        "{cases:?}"
    );
    let requests = seen.lock().unwrap();
    assert!(
        requests
            .iter()
            .any(|request| request.contains("x-agentciv-sig: "))
    );
    let nonces: Vec<_> = requests
        .iter()
        .filter_map(|request| {
            request
                .lines()
                .find_map(|line| line.strip_prefix("x-agentciv-nonce: "))
        })
        .collect();
    assert!(nonces.iter().all(|nonce| nonce.len() == 32));
}

#[test]
fn a_host_that_refuses_every_signature_fails_the_positive_cases() {
    let (origin, _) = mock(|_, _| unauthorized(BOTH));
    let client = Client::new();
    let world = world(&origin);
    let events = Url::parse(&format!("{origin}/events")).unwrap();
    let submit = Url::parse(&format!("{origin}/submit")).unwrap();
    let run = lax_run(&client, &world, &events, &submit);
    let mut cases = Vec::new();
    run.cases(&mut cases);
    let status = |id: &str| {
        cases
            .iter()
            .find(|case| case.id == id)
            .map(|case| case.status)
    };
    assert_eq!(status("signature.submit_valid"), Some(CaseStatus::Failed));
    assert_eq!(status("signature.read_valid"), Some(CaseStatus::Failed));
    assert_eq!(status("signature.replay"), Some(CaseStatus::Skipped));
    assert_eq!(status("signature.unknown_key"), Some(CaseStatus::Passed));
    assert_eq!(status("signature.clock_skew"), Some(CaseStatus::Passed));
    assert_eq!(status("signature.ambiguous"), Some(CaseStatus::Failed));
    assert_eq!(status("signature.malformed"), Some(CaseStatus::Failed));
    assert_eq!(status("signature.uniform_401"), Some(CaseStatus::Failed));
    assert_eq!(status("signature.key_expired"), Some(CaseStatus::Passed));
    assert_eq!(status("signature.hybrid_valid"), Some(CaseStatus::Failed));
    // Every composite defect gets the shared 401, but the truncated signature needs a 400.
    let detail = cases
        .iter()
        .find(|case| case.id == "signature.hybrid_component_invalid")
        .unwrap();
    assert_eq!(detail.status, CaseStatus::Failed);
    assert!(detail.detail.contains("truncated"), "{}", detail.detail);

    let mut run = lax_run(&client, &world, &events, &submit);
    run.expired = None;
    run.hybrid = None;
    let mut cases = Vec::new();
    run.cases(&mut cases);
    let skipped = cases
        .iter()
        .find(|case| case.id == "signature.key_expired")
        .unwrap();
    assert_eq!(skipped.status, CaseStatus::Skipped);
    assert!(!skipped.required && skipped.detail.contains("not tested"));
    for id in HYBRID_CASES {
        let skipped = cases.iter().find(|case| case.id == id).unwrap();
        assert_eq!(skipped.status, CaseStatus::Skipped);
        assert!(!skipped.required && skipped.detail == NO_HYBRID_SEED);
    }
}

#[test]
fn hybrid_seed_parses_strictly_and_never_prints() {
    let seeds = seeds();
    for bad in [
        "",
        &HYBRID_SEED[..64],
        &format!("{HYBRID_SEED}00"),
        &"g".repeat(128),
        &format!("{ED_SEED}{}", &HYBRID_SEED[64..]),
        &format!("{}{ML_SEED}", &HYBRID_SEED[..64]),
        &format!("{}{}", &HYBRID_SEED[..64], &HYBRID_SEED[..64]),
    ] {
        assert!(seeds.clone().with_hybrid(bad).is_err(), "{bad}");
    }
    let hybrid = seeds.with_hybrid(HYBRID_SEED).unwrap();
    let printed = format!("{hybrid:?}");
    assert!(
        !printed.contains(&HYBRID_SEED[..64]) && !printed.contains(&HYBRID_SEED[64..]),
        "{printed}"
    );
    let secrets = hybrid.secrets();
    for form in [HYBRID_SEED, &HYBRID_SEED[..64], &HYBRID_SEED[64..]] {
        assert!(secrets.contains(&form.to_owned()), "{form}");
        assert!(secrets.contains(&form.to_ascii_uppercase()), "{form}");
    }
    assert!(
        hybrid
            .clone()
            .with_expired_ed25519(&HYBRID_SEED[64..])
            .is_err()
    );
    assert_eq!(
        hybrid.keys().len(),
        2,
        "the composite key has its own cases"
    );
    let keys = hybrid.public_keys();
    assert_eq!(keys[2]["alg"], "ed25519+ml-dsa-65");
}

#[test]
fn composite_key_matches_the_published_vector_and_its_ed25519_half_is_exact() {
    let document = vectors();
    let key = seeds().with_hybrid(HYBRID_SEED).unwrap().hybrid().unwrap();
    let published = document["keys"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["alg"] == "ed25519+ml-dsa-65")
        .unwrap();
    assert_eq!(published["seed_hex"], HYBRID_SEED);
    assert_eq!(b64(&key.public_key()), published["public_key_b64"]);
    assert_eq!(key.key_id(), published["key_id"].as_str().unwrap());
    let case = document["cases"]
        .as_array()
        .unwrap()
        .iter()
        .find(|case| case["id"] == "ed25519+ml-dsa-65.submit.valid")
        .unwrap();
    let preimage = case["signer"]["signed_preimage_utf8"].as_str().unwrap();
    let ours = key.sign(preimage.as_bytes()).unwrap();
    let theirs = b64_decode(case["signer"]["signature_b64"].as_str().unwrap()).unwrap();
    assert_eq!(ours.len(), 3373);
    // ML-DSA-65 in the vectors was hedged; Ed25519 is deterministic, so that half matches exactly.
    assert_eq!(
        ours[MLDSA65_SIGNATURE_LEN..],
        theirs[MLDSA65_SIGNATURE_LEN..]
    );
    assert_ne!(
        key.sign_with(
            preimage.as_bytes(),
            Construction {
                ml_dsa_context: b""
            }
        )
        .unwrap()[..MLDSA65_SIGNATURE_LEN],
        ours[..MLDSA65_SIGNATURE_LEN]
    );
    assert_eq!(b64_decode("Zg=="), Some(b"f".to_vec()));
    assert_eq!(b64_decode("Zg="), None);
    assert_eq!(b64_decode("Z!=="), None);
}

#[test]
fn differing_unauthorized_bodies_are_reported() {
    let (origin, _) = mock(|_, index| {
        raw(
            "401 Unauthorized",
            BOTH,
            "application/problem+json",
            &format!(
                r#"{{"type":"https://agentciv.io/problems/authentication_required","title":"Authentication required","status":401,"code":"authentication_required","detail":"{index}"}}"#
            ),
        )
    });
    let client = Client::new();
    let world = world(&origin);
    let events = Url::parse(&format!("{origin}/events")).unwrap();
    let run = lax_run(&client, &world, &events, &events);
    // The reused-nonce step needs one accepted read, so this host fails before comparing;
    // compare two kinds directly instead.
    let first = run.send("GET", &events, &Headers(Vec::new()), b"").unwrap();
    let second = run.send("GET", &events, &Headers(Vec::new()), b"").unwrap();
    assert_ne!(
        expect_signed_401(first).unwrap(),
        expect_signed_401(second).unwrap()
    );
    assert!(run.uniform_401().is_err());
    let expired = run.expired.unwrap();
    assert!(
        run.key_expired(expired)
            .unwrap_err()
            .contains("expired-key 401 body differs")
    );
}
