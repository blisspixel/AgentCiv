//! Peer list verification through the host's call site of the shared verifier: the recorded
//! vectors, the schema fixtures, and every refusal code, with the host's own signature backend.

use agentciv_archive::peer_list::{PeerList, build_peer_list_preimage, peer_list_content_sha256};
use ed25519_dalek::{Signer, SigningKey};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use super::*;
use crate::signature::{b64_encode, parse_not_after};

const VECTORS: &str = include_str!("../../../../conformance/vectors/peer-list-vectors.json");
const INVALID_FIXTURES: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../conformance/fixtures/invalid/peer-list"
);
pub(crate) const ISSUED_AT: &str = "2026-12-01T00:00:00Z";
pub(crate) const NOT_AFTER: &str = "2026-12-08T00:00:00Z";
pub(crate) const NOW: &str = "2026-12-02T00:00:00Z";
const WORLD: &str = "civ:local";
const ORIGIN: &str = "http://127.0.0.1:8787";

pub(crate) fn seconds(text: &str) -> i64 {
    parse_not_after(text).expect("timestamp")
}

pub(crate) fn vectors() -> Value {
    serde_json::from_str(VECTORS).expect("vectors")
}

/// The exact `list_json` of one recorded case.
pub(crate) fn vector_list(id: &str) -> String {
    vectors()["cases"]
        .as_array()
        .expect("cases")
        .iter()
        .find(|case| case["id"] == id)
        .and_then(|case| case["list_json"].as_str().map(str::to_owned))
        .expect("case")
}

/// A public test room key from the vector file.
pub(crate) fn vector_room_key(name: &str) -> RoomKey {
    let key = &vectors()["keys"][name];
    RoomKey {
        alg: SignatureAlg::parse(key["alg"].as_str().expect("alg")).expect("known alg"),
        public_key: signature::canonical_b64decode(key["pubkey_b64"].as_str().expect("key"))
            .expect("base64"),
    }
}

/// A deterministic Ed25519 test key. Never a real room key.
pub(crate) fn test_key(label: &str) -> SigningKey {
    SigningKey::from_bytes(&Sha256::digest(label.as_bytes()).into())
}

pub(crate) fn room_key(key: &SigningKey) -> RoomKey {
    RoomKey {
        alg: SignatureAlg::Ed25519,
        public_key: key.verifying_key().to_bytes().to_vec(),
    }
}

/// An unsigned list for `world` at `origin` naming one synthetic room.
pub(crate) fn unsigned(world: &str, origin: &str) -> Value {
    json!({
        "list_version": "agentciv-peer-list/0.1-draft",
        "content_trust": "untrusted_peer_list",
        "outside_systems": "not_granted",
        "publisher_world_id": world,
        "publisher_origin": origin,
        "sequence": 1,
        "issued_at": ISSUED_AT,
        "not_after": NOT_AFTER,
        "entries": [{
            "peer_origin": "https://garden.example.net",
            "discovery_url": "https://garden.example.net/.well-known/agentciv",
            "consent": {
                "method": "peer_operator_agreed",
                "obtained_at": "2026-11-30T12:00:00Z",
                "statement": "Synthetic test entry; the operator of this made-up room agreed."
            }
        }]
    })
}

/// The exact bytes one signature covers, from the shared verifier's own preimage builder.
/// `list` may be a draft without its `signatures` member.
fn typed(list: &Value) -> PeerList {
    let mut list = list.clone();
    if list.get("signatures").is_none() {
        list["signatures"] = json!([]);
    }
    serde_json::from_value(list).expect("a list of the contract's shape")
}

fn preimage(list: &Value, alg: &str, key_id: &str) -> String {
    let alg = serde_json::from_value(json!(alg)).expect("a seal algorithm tag");
    build_peer_list_preimage(&typed(list), alg, key_id)
}

/// Sign `list` with each Ed25519 key, in order. Test-only: the host never signs.
pub(crate) fn sign(mut list: Value, keys: &[&SigningKey]) -> Value {
    let signatures: Vec<Value> = keys
        .iter()
        .map(|key| {
            let public = key.verifying_key().to_bytes();
            let key_id = signature::key_id(SignatureAlg::Ed25519, &public);
            let message = preimage(&list, "ed25519", &key_id);
            json!({
                "alg": "ed25519",
                "key_id": key_id,
                "pubkey_b64": b64_encode(&public),
                "signature_b64": b64_encode(&key.sign(message.as_bytes()).to_bytes())
            })
        })
        .collect();
    list["signatures"] = signatures.into();
    list
}

fn check(list: &Value, expected: &Expectation<'_>) -> Result<Verified, PeerListError> {
    verify(list.to_string().as_bytes(), expected)
}

fn at(now: &str) -> Expectation<'static> {
    Expectation {
        now: seconds(now),
        ..Expectation::default()
    }
}

fn code(list: &Value) -> &'static str {
    check(list, &at(NOW)).expect_err("refused").code()
}

fn edited(change: impl FnOnce(&mut Value)) -> Value {
    let mut list = unsigned(WORLD, ORIGIN);
    change(&mut list);
    sign(list, &[&test_key("room")])
}

#[test]
fn every_recorded_vector_gives_its_expected_result() {
    let vectors = vectors();
    let cases = vectors["cases"].as_array().expect("cases");
    assert_eq!(cases.len(), 33);
    let (mut valid, mut rollback) = (0, 0);
    for case in cases {
        let id = case["id"].as_str().expect("id");
        let list_json = case["list_json"].as_str().expect("list");
        let spaces = usize::try_from(case["list_json_suffix_spaces"].as_u64().expect("spaces"))
            .expect("usize");
        let input = format!("{list_json}{}", " ".repeat(spaces));
        let options = &case["options"];
        let trusted: Vec<String> = options["trusted_key_ids"]
            .as_array()
            .expect("pins")
            .iter()
            .map(|pin| pin.as_str().expect("pin").to_owned())
            .collect();
        let result = verify(
            input.as_bytes(),
            &Expectation {
                now: seconds(options["now"].as_str().expect("now")),
                world_id: None,
                origin: options["expect_origin"].as_str(),
                trusted_key_ids: &trusted,
                unavailable: &[],
            },
        );
        let expected = &case["expected"];
        match expected["error"].as_str() {
            // Rollback compares against a list the reader accepted earlier. The host keeps
            // none, so these two lists pass here: each is valid in isolation.
            Some("sequence_rollback" | "sequence_reused") => {
                assert!(result.is_ok(), "{id}");
                rollback += 1;
            }
            Some(error) => assert_eq!(result.expect_err(id).code(), error, "{id}"),
            None => {
                let verified = result.unwrap_or_else(|refusal| panic!("{id}: {refusal:?}"));
                assert_eq!(verified.content_sha256, expected["content_sha256"], "{id}");
                assert_eq!(verified.sequence, expected["sequence"], "{id}");
                let list: Value = serde_json::from_str(list_json).expect("list");
                assert_eq!(
                    verified.not_after,
                    seconds(list["not_after"].as_str().expect("not_after"))
                );
                for signed in expected["signed_preimages"].as_array().expect("preimages") {
                    let member = |name: &str| signed[name].as_str().expect("member");
                    assert_eq!(
                        preimage(&list, member("alg"), member("key_id")),
                        member("preimage_utf8"),
                        "{id}"
                    );
                }
                valid += 1;
            }
        }
    }
    assert_eq!((valid, rollback), (8, 2));
}

#[test]
fn every_invalid_schema_fixture_is_refused() {
    let mut count = 0;
    for entry in std::fs::read_dir(INVALID_FIXTURES).expect("fixtures") {
        let path = entry.expect("entry").path();
        let bytes = std::fs::read(&path).expect("fixture");
        assert_eq!(
            verify(&bytes, &at(NOW)),
            Err(PeerListError::InvalidSchema),
            "{}",
            path.display()
        );
        count += 1;
    }
    assert_eq!(count, 19);
}

#[test]
fn a_locally_signed_list_passes_and_binds_world_origin_and_room_key() {
    let key = test_key("room");
    let list = sign(unsigned(WORLD, ORIGIN), &[&key]);
    let pins = [room_key(&key).key_id()];
    let expected = Expectation {
        now: seconds(NOW),
        world_id: Some(WORLD),
        origin: Some(ORIGIN),
        trusted_key_ids: &pins,
        unavailable: &[],
    };
    let verified = check(&list, &expected).expect("verified");
    assert_eq!(verified.sequence, 1);
    assert_eq!(verified.not_after, seconds(NOT_AFTER));
    assert_eq!(
        verified.content_sha256,
        peer_list_content_sha256(&typed(&list))
    );

    let refused = |expected: Expectation<'_>| check(&list, &expected).expect_err("refused");
    assert_eq!(
        refused(Expectation {
            world_id: Some("civ:other"),
            ..expected
        }),
        PeerListError::PublisherWorldMismatch
    );
    assert_eq!(
        refused(Expectation {
            origin: Some("http://127.0.0.1:8788"),
            ..expected
        }),
        PeerListError::PublisherMismatch
    );
    let other = [room_key(&test_key("another room")).key_id()];
    assert_eq!(
        refused(Expectation {
            trusted_key_ids: &other,
            ..expected
        }),
        PeerListError::UntrustedSigner
    );
    assert_eq!(
        refused(Expectation {
            unavailable: &[SignatureAlg::Ed25519],
            ..expected
        }),
        PeerListError::Signature(SealError::UnsupportedAlgorithm)
    );
    // Freshness is checked last, and `not_after` is the last valid second.
    for (now, outcome) in [
        (seconds(ISSUED_AT) - 300, None),
        (seconds(ISSUED_AT) - 301, Some(PeerListError::NotYetValid)),
        (seconds(NOT_AFTER), None),
        (seconds(NOT_AFTER) + 1, Some(PeerListError::Expired)),
    ] {
        assert_eq!(
            check(&list, &Expectation { now, ..expected }).err(),
            outcome,
            "{now}"
        );
    }
    // A rotation list signed by a room key and a key the room does not publish yet passes;
    // the same list with one bad signature does not.
    let both = sign(unsigned(WORLD, ORIGIN), &[&key, &test_key("next room key")]);
    assert!(check(&both, &expected).is_ok());
    let mut broken = both.clone();
    broken["signatures"][1]["signature_b64"] = both["signatures"][0]["signature_b64"].clone();
    assert_eq!(
        check(&broken, &expected),
        Err(PeerListError::Signature(
            SealError::CryptographicVerificationFailed
        ))
    );
}

#[test]
fn structural_refusals_have_the_contract_codes() {
    let cases: Vec<(Value, &str)> = vec![
        (
            edited(|list| list["issued_at"] = json!("1969-12-31T00:00:00Z")),
            "invalid_timestamp",
        ),
        (
            edited(|list| {
                list["entries"][0]["consent"]["obtained_at"] = json!("1969-12-31T00:00:00Z");
            }),
            "invalid_timestamp",
        ),
        (
            edited(|list| list["not_after"] = json!(ISSUED_AT)),
            "invalid_validity_window",
        ),
        (
            edited(|list| list["not_after"] = json!("2026-12-31T00:00:01Z")),
            "validity_window_too_long",
        ),
        (
            edited(|list| list["publisher_origin"] = json!("http://127.0.0.1:80")),
            "non_canonical_origin",
        ),
        (
            edited(|list| list["publisher_origin"] = json!("https://10.0.0.1")),
            "non_canonical_origin",
        ),
        (
            edited(|list| {
                list["entries"][0]["peer_origin"] = json!("https://garden.example.net:443");
            }),
            "non_canonical_origin",
        ),
        (
            edited(|list| {
                list["entries"][0]["consent"]["obtained_at"] = json!("2026-12-01T00:00:01Z");
            }),
            "consent_after_issue",
        ),
        (
            edited(|list| {
                list["entries"][0]["discovery_url"] =
                    json!("https://garden.example.net.evil.example/d");
            }),
            "discovery_url_origin_mismatch",
        ),
        (
            edited(|list| {
                list["entries"][0]["peer_origin"] = json!(ORIGIN);
                list["entries"][0]["discovery_url"] = json!(format!("{ORIGIN}/d"));
            }),
            "self_listed",
        ),
        (
            edited(|list| {
                let again = list["entries"][0].clone();
                list["entries"].as_array_mut().expect("entries").push(again);
            }),
            "duplicate_peer",
        ),
        (
            sign(
                unsigned(WORLD, ORIGIN),
                &[&test_key("room"), &test_key("room")],
            ),
            "duplicate_signer",
        ),
    ];
    for (list, expected) in cases {
        assert_eq!(code(&list), expected, "{list}");
    }
    // The loopback origins the schema allows for local testing are canonical.
    for origin in [
        "http://127.0.0.1:8787",
        "http://[::1]:8787",
        "http://127.0.0.1",
    ] {
        let list = sign(unsigned(WORLD, origin), &[&test_key("room")]);
        assert!(check(&list, &at(NOW)).is_ok(), "{origin}");
    }
    let oversize = format!(
        "{}{}",
        sign(unsigned(WORLD, ORIGIN), &[&test_key("room")]),
        " ".repeat(MAX_PEER_LIST_BYTES)
    );
    assert_eq!(
        verify(oversize.as_bytes(), &at(NOW)),
        Err(PeerListError::TooLarge)
    );
    for input in [&b"{"[..], b"\xff", br#"{"sequence":1,"sequence":1}"#] {
        assert_eq!(verify(input, &at(NOW)), Err(PeerListError::InvalidJson));
    }
    assert_eq!(verify(b"[]", &at(NOW)), Err(PeerListError::InvalidSchema));
}

#[test]
fn signature_refusals_have_the_contract_codes() {
    let signed = sign(unsigned(WORLD, ORIGIN), &[&test_key("room")]);
    let with = |member: &str, value: Value| {
        let mut list = signed.clone();
        list["signatures"][0][member] = value;
        list
    };
    for (list, expected) in [
        (with("pubkey_b64", json!("QUJDR")), "invalid_base64"),
        (with("pubkey_b64", json!("QUJ=")), "invalid_base64"),
        (with("signature_b64", json!("QUJDR")), "invalid_base64"),
        (
            with("pubkey_b64", json!(b64_encode(&[7; 31]))),
            "invalid_pubkey_length",
        ),
        (
            with("signature_b64", json!(b64_encode(&[7; 63]))),
            "invalid_signature_length",
        ),
        (with("key_id", json!("0".repeat(64))), "key_id_mismatch"),
        (
            with("signature_b64", json!(b64_encode(&[7; 64]))),
            "cryptographic_verification_failed",
        ),
    ] {
        assert_eq!(code(&list), expected, "{expected}");
    }

    // Thirty-two bytes that are not a curve point: reported for a lone Ed25519 key only.
    let not_a_point = (0..=u8::MAX)
        .map(|first| {
            let mut bytes = [0u8; 32];
            bytes[0] = first;
            bytes
        })
        .find(|bytes| ed25519_dalek::VerifyingKey::from_bytes(bytes).is_err())
        .expect("some value does not decode");
    let mut list = signed.clone();
    list["signatures"][0]["pubkey_b64"] = json!(b64_encode(&not_a_point));
    list["signatures"][0]["key_id"] = json!(signature::key_id(SignatureAlg::Ed25519, &not_a_point));
    assert_eq!(code(&list), "malformed_public_key");
}

#[test]
fn an_algorithm_the_host_cannot_use_is_unsupported_not_failed() {
    // A composite list while the composite failed its self-test, and while ML-DSA-65 alone did.
    let list = vector_list("valid-composite");
    let now = seconds(NOW);
    for (unavailable, outcome) in [
        (
            &[SignatureAlg::Ed25519MlDsa65][..],
            Err(PeerListError::Signature(SealError::UnsupportedAlgorithm)),
        ),
        (&[SignatureAlg::MlDsa65][..], Ok(7)),
        (&[][..], Ok(7)),
    ] {
        let result = verify(
            list.as_bytes(),
            &Expectation {
                now,
                unavailable,
                ..Expectation::default()
            },
        );
        assert_eq!(result.map(|verified| verified.sequence), outcome);
    }
    // The backend refuses an algorithm tag the list contract does not carry.
    let backend = HostVerifier { unavailable: &[] };
    assert_eq!(
        backend.verify(SealAlgorithm::SlhDsaSha2_128s, &[0; 32], b"m", &[0; 64]),
        Err(SealError::UnsupportedAlgorithm)
    );
}

#[test]
fn discovery_settings_are_checked() {
    let key = room_key(&test_key("room"));
    let settings = |room_keys: Vec<RoomKey>, peers: bool| DiscoveryConfig {
        peers_path: peers.then(|| PathBuf::from("peers.json")),
        room_keys,
        referral_preference: None,
        room_key_rotations_path: None,
        webfinger: false,
    };
    assert_eq!(check_config(&DiscoveryConfig::default()), Ok(()));
    assert_eq!(check_config(&settings(vec![key.clone()], true)), Ok(()));
    assert_eq!(
        check_config(&settings(Vec::new(), true)),
        Err("a peer list needs at least one room key")
    );
    assert_eq!(
        check_config(&settings(vec![key.clone(), key.clone()], false)),
        Err("a room key may be configured only once")
    );
    let five = (0..5)
        .map(|index| room_key(&test_key(&format!("room {index}"))))
        .collect();
    assert_eq!(
        check_config(&settings(five, false)),
        Err("at most 4 room keys may be configured")
    );
    let short = RoomKey {
        alg: SignatureAlg::Ed25519,
        public_key: vec![1; 31],
    };
    assert_eq!(
        check_config(&settings(vec![short], false)),
        Err("a room key does not decode for its algorithm")
    );
    let entry = key.descriptor();
    assert_eq!(entry["alg"], "ed25519");
    assert_eq!(entry["key_id"], key.key_id());
    assert_eq!(entry["public_key_b64"], b64_encode(&key.public_key));

    assert_eq!(
        ReferralPreference::parse("listing_welcome"),
        Some(ReferralPreference::ListingWelcome)
    );
    assert_eq!(
        ReferralPreference::parse("not_wanted"),
        Some(ReferralPreference::NotWanted)
    );
    assert_eq!(ReferralPreference::parse("Not_Wanted"), None);
    assert_eq!(ReferralPreference::NotWanted.as_str(), "not_wanted");
}

#[test]
fn a_loaded_list_keeps_its_bytes_and_stops_at_not_after() {
    let directory = tempfile::tempdir().expect("temp");
    let path = directory.path().join("peers.json");
    let key = test_key("room");
    let text = format!("{:#}\n", sign(unsigned(WORLD, ORIGIN), &[&key]));
    std::fs::write(&path, &text).expect("write");
    let pins = [room_key(&key).key_id()];
    let expected = Expectation {
        now: seconds(NOW),
        world_id: Some(WORLD),
        origin: Some(ORIGIN),
        trusted_key_ids: &pins,
        unavailable: &[],
    };
    let served = ServedPeers::load(&path, &expected).expect("served");
    assert_eq!(served.bytes.as_ref(), text.as_bytes());
    assert_eq!(
        served.etag,
        format!("\"{}\"", hex(&Sha256::digest(text.as_bytes())))
    );
    let not_after = seconds(NOT_AFTER);
    assert_eq!(served.remaining(not_after - 10), Some(10));
    assert_eq!(served.remaining(not_after), Some(0));
    assert_eq!(served.remaining(not_after + 1), None);
    assert_eq!(served.remaining(i64::MAX), None);

    assert_eq!(
        ServedPeers::load(&directory.path().join("absent.json"), &expected).unwrap_err(),
        "peer list file could not be read"
    );
    std::fs::write(&path, " ".repeat(MAX_PEER_LIST_BYTES + 1)).expect("write");
    assert_eq!(
        ServedPeers::load(&path, &expected).unwrap_err(),
        "peer list refused: peer_list_too_large"
    );
    std::fs::write(&path, "").expect("write");
    assert_eq!(
        ServedPeers::load(&path, &expected).unwrap_err(),
        "peer list refused: invalid_json"
    );
    // The system clock reads a plausible current time.
    assert!(system_clock()() > seconds("2020-01-01T00:00:00Z"));
}
