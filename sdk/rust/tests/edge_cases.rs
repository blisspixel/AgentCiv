//! Targeted error-branch and boundary unit coverage across `agentciv-commons` modules.

use agentciv_archive::SealAlgorithm;
use agentciv_archive::issue::SealKey;
use agentciv_commons::sanitize::{escape_controls, is_hidden_or_control};
use agentciv_commons::wire::MAX_RESPONSE_BYTES;
use agentciv_commons::{
    ArtifactCitation, ArtifactRevisionDraft, BbsPreimageInput, CheckpointBasis, ClientProfile,
    CommonsClient, CommonsRequestInput, ContinuityNote, DeclineDraft, HttpTransport, HttpWire,
    MessageDraft, Method, PreparedSubmission, SdkError, SubmissionKind, SubmitOutcome,
    TownSquareClient, WireError, WithdrawalDraft, bbs_preimage, classify_resume, load_signing_key,
    parse_rfc3339_utc, short_fingerprint, sign_commons_request, verify_hashcash_pow,
    verify_preimage_signature_b64,
};
use serde_json::{Map, Value, json};
use std::collections::BTreeSet;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::Mutex;
use tempfile::TempDir;

type WireAnswer = Result<(u16, Vec<u8>), WireError>;

struct ScriptWire {
    responses: Mutex<Vec<WireAnswer>>,
}

impl ScriptWire {
    fn from_results(items: Vec<WireAnswer>) -> Self {
        Self {
            responses: Mutex::new(items),
        }
    }
}

impl HttpWire for ScriptWire {
    fn request(
        &self,
        _method: Method,
        _url: &str,
        _bearer_token: Option<&str>,
        _body: Option<&[u8]>,
        _headers: &[(&str, &str)],
    ) -> Result<(u16, Vec<u8>), WireError> {
        self.responses.lock().unwrap().remove(0)
    }
}

fn ok_json(v: Value) -> Result<(u16, Vec<u8>), WireError> {
    Ok((200, v.to_string().into_bytes()))
}

fn world_doc(world: &str, extras: Value) -> Value {
    let mut base = json!({
        "type": "world",
        "profile": "http-commons/0.1-draft",
        "id": world,
        "title": "Unit World",
        "capabilities": [
            "events.read",
            "messages.submit",
            "collaboration.submit",
            "events.search",
            "events.changes",
            "submit.terms.condition",
            "auth.signature"
        ],
        "endpoints": {
            "events": "http://127.0.0.1:8787/events",
            "submit": "http://127.0.0.1:8787/submit",
            "collaborate": "http://127.0.0.1:8787/collaborate",
            "changes": "http://127.0.0.1:8787/changes"
        },
        "submit_terms_revision": "0".repeat(64),
        "history": { "visibility": "members", "retention_seconds": 600 },
        "authentication": {
            "signature": {
                "preimage": "agentciv-commons-req-v1",
                "canonical_origin": "http://127.0.0.1:8787",
                "algorithms": ["ed25519"],
                "clock_skew_seconds": 300
            }
        },
        "limits": { "max_payload_bytes": 4096 }
    });
    if let (Some(base_obj), Some(ext_obj)) = (base.as_object_mut(), extras.as_object()) {
        for (k, v) in ext_obj {
            base_obj.insert(k.clone(), v.clone());
        }
    }
    base
}

fn dummy_profile(world: &str) -> ClientProfile {
    ClientProfile::with_token("http://127.0.0.1:8787", world, "agent:a", "secret-tok").unwrap()
}

#[test]
fn profile_parsing_and_file_loading_cover_error_branches() {
    assert!(ClientProfile::with_token("http://127.0.0.1:8787", "", "agent:a", "tok").is_err());
    assert!(
        ClientProfile::with_token("http://127.0.0.1:8787", "civ:x", "agent:a", "bad tok").is_err()
    );
    assert!(ClientProfile::from_json_str(&"x".repeat(70_000)).is_err());
    assert!(ClientProfile::from_json_str("{bad json").is_err());
    assert!(
        ClientProfile::from_json_str(
            "{\"origin\":\"http://127.0.0.1:8787\",\"world\":\"civ:x\",\"principal\":\"agent:a\"}"
        )
        .is_err()
    );
    assert!(ClientProfile::from_json_str("{\"origin\":\"http://127.0.0.1:8787\",\"world\":\"civ:x\",\"principal\":\"agent:a\",\"token\":\"bad space\"}").is_err());
    assert!(ClientProfile::from_json_str("{\"origin\":\"http://127.0.0.1:8787\",\"world\":\"civ:x\",\"principal\":\"agent:a\",\"token\":\"t\",\"key_not_after\":\"2030-01-01T00:00:00Z\"}").is_err());
    assert!(ClientProfile::from_json_str("{\"origin\":\"http://127.0.0.1:8787\",\"world\":\"civ:x\",\"principal\":\"agent:a\",\"key_file\":\"k.json\",\"key_not_after\":\"bad\"}").is_err());
    assert!(ClientProfile::from_json_str("{\"origin\":\"http://127.0.0.1:8787\",\"world\":\"civ:x\",\"principal\":\"agent:a\",\"token\":\"t\",\"members\":\"nope\"}").is_err());
    assert!(ClientProfile::from_json_str("{\"origin\":\"http://127.0.0.1:8787\",\"world\":\"civ:x\",\"principal\":\"agent:a\",\"token\":\"t\",\"members\":[\"a\",\"\x01\"]}").is_err());

    let dir = TempDir::new().unwrap();
    assert!(ClientProfile::load(&dir.path().join("missing.json")).is_err());
    let non_utf8 = dir.path().join("bin.json");
    std::fs::write(&non_utf8, [0xFF_u8, 0xFE]).unwrap();
    assert!(ClientProfile::load(&non_utf8).is_err());

    // Malformed & unsupported algorithm signing key files.
    let bad_key_path = dir.path().join("bad-key.json");
    std::fs::write(&bad_key_path, "{\"key_file_version\":\"wrong\"}").unwrap();
    assert!(load_signing_key(&bad_key_path).is_err());
    let client_with_bad_key = dir.path().join("client-bad-key.json");
    std::fs::write(
        &client_with_bad_key,
        "{\"origin\":\"http://127.0.0.1:8787\",\"world\":\"civ:x\",\"principal\":\"agent:a\",\"key_file\":\"bad-key.json\"}",
    )
    .unwrap();
    assert!(ClientProfile::load(&client_with_bad_key).is_err());

    let key = SealKey::generate(SealAlgorithm::Ed25519, "2026-12-25T00:00:00Z").unwrap();
    let arc_key = std::sync::Arc::new(key);
    assert!(
        ClientProfile::with_signing_key(
            "http://127.0.0.1:8787",
            "",
            "agent:a",
            arc_key.clone(),
            None
        )
        .is_err()
    );
    let valid_key_prof = ClientProfile::with_signing_key(
        "http://127.0.0.1:8787",
        "civ:x",
        "agent:a",
        arc_key,
        Some(10),
    )
    .unwrap();
    assert!(format!("{valid_key_prof:?}").contains("signing_key"));
}

#[test]
fn discovery_events_search_changes_and_submit_handle_host_faults() {
    let w = "civ:edge";
    // Discovery refusal variants.
    for resp in [
        Err(WireError::Uncertain),
        Ok((503, b"{}".to_vec())),
        Ok((200, b"{bad".to_vec())),
        ok_json(json!({"type": "not_world"})),
        ok_json(json!({"type": "world", "id": "civ:other", "profile": "http-commons/0.1-draft"})),
        ok_json(json!({"type": "world", "id": w, "profile": "wrong"})),
        ok_json(
            json!({"type": "world", "id": w, "profile": "http-commons/0.1-draft", "endpoints": {"events": "http://127.0.0.1:9999/e", "submit": "http://127.0.0.1:8787/s"}}),
        ),
        ok_json(
            json!({"type": "world", "id": w, "profile": "http-commons/0.1-draft", "endpoints": {"events": "http://127.0.0.1:8787/e?x=1", "submit": "http://127.0.0.1:8787/s"}}),
        ),
        ok_json(
            json!({"type": "world", "id": w, "profile": "http-commons/0.1-draft", "endpoints": {"submit": "http://127.0.0.1:8787/s"}}),
        ),
        ok_json(
            json!({"type": "world", "id": w, "profile": "http-commons/0.1-draft", "endpoints": {"events": "http://127.0.0.1:8787/e"}}),
        ),
        ok_json(world_doc(w, json!({"submit_terms_revision": "bad"}))),
    ] {
        let mut c =
            CommonsClient::with_wire(dummy_profile(w), ScriptWire::from_results(vec![resp]));
        assert!(c.discover().is_err());
    }

    // Events, changes, search, and receipt error branches.
    let mut c = CommonsClient::with_wire(
        dummy_profile(w),
        ScriptWire::from_results(vec![
            ok_json(world_doc(w, json!({}))),
            Ok((
                410,
                json!({"code": "cursor_expired", "detail": "expired"})
                    .to_string()
                    .into_bytes(),
            )),
            ok_json(
                json!({"type": "wrong", "protocol_version": "0.1-draft", "world": w, "events": [], "next_cursor": "1", "has_more": false}),
            ),
            ok_json(
                json!({"type": "event_page", "protocol_version": "0.1-draft", "world": w, "events": [], "next_cursor": "1", "has_more": false}),
            ), // validate without prefix_sha256
            Ok((404, b"not-json".to_vec())), // changes 404
            ok_json(json!({"type": "wrong", "protocol_version": "0.1-draft", "world": w})), // changes invalid header
            ok_json(
                json!({"type": "search_page", "protocol_version": "0.1-draft", "world": w, "events": [], "next": 123}),
            ), // bad next
            Ok((500, b"{}".to_vec())), // unknown submit outcome
            ok_json(json!({"type": "receipt", "status": "wrong", "world": w, "record_id": "m1"})), // unusable receipt
        ]),
    );
    assert!(c.profile().world == w);
    assert!(c.events(Some("0"), false).is_err());
    assert!(c.events(None, false).is_err());
    assert!(c.events(None, true).is_err());
    assert!(c.search("", None, None).is_err());
    assert!(c.search("secret-tok", None, None).is_err());
    assert!(c.changes(None).is_err());
    assert!(c.changes(Some("1")).is_err());
    assert!(c.search("ok", Some("harbor"), None).is_err());

    let prep = PreparedSubmission {
        kind: SubmissionKind::Message,
        record_type: "message".to_owned(),
        record_id: "m1".to_owned(),
        payload_utf8: "{}".to_owned(),
    };
    assert!(matches!(
        c.submit_message(&prep, None),
        SubmitOutcome::Unknown { status: 500, .. }
    ));
    assert!(matches!(
        c.submit_message(&prep, None),
        SubmitOutcome::UnusableReceipt
    ));

    // Capabilities missing paths (`messages.submit`, `collaboration.submit`, `events.changes`, `events.search`).
    let min_doc = json!({
        "type": "world",
        "profile": "http-commons/0.1-draft",
        "id": w,
        "title": "Minimal",
        "capabilities": ["events.read"],
        "endpoints": {
            "events": "http://127.0.0.1:8787/events",
            "submit": "http://127.0.0.1:8787/submit"
        },
        "history": { "visibility": "members" },
        "limits": { "max_payload_bytes": 40 }
    });
    let mut min_client = CommonsClient::with_wire(
        dummy_profile(w),
        ScriptWire::from_results(vec![ok_json(min_doc)]),
    );
    assert!(min_client.changes(None).is_err());
    assert!(min_client.search("hi", None, None).is_err());
    assert!(
        min_client
            .prepare_message(&MessageDraft {
                to: vec!["agent:b".to_owned()],
                text: "x".to_owned(),
                topic: None,
                re: None,
                id: None,
            })
            .is_err()
    );
    let dummy_collab = PreparedSubmission {
        kind: SubmissionKind::Collaboration,
        record_type: "objection".to_owned(),
        record_id: "c1".to_owned(),
        payload_utf8: "{}".to_owned(),
    };
    assert!(
        matches!(min_client.submit_collaboration(&dummy_collab, None), SubmitOutcome::NotSent(ref e) if e.code == "collaboration_unavailable")
    );
}

#[test]
fn collaboration_signing_sanitize_and_town_square_validation_paths() {
    assert!(is_hidden_or_control('\u{202e}'));
    assert!(is_hidden_or_control('\u{FEFF}'));
    assert_eq!(escape_controls("a\nb\tc\u{200b}", true), "a\nb    c\\u200b");

    // Date parser & signing error branches.
    assert!(parse_rfc3339_utc("2024-02-29T23:59:59Z").is_some()); // leap day
    assert!(parse_rfc3339_utc("2025-02-29T00:00:00Z").is_none()); // non-leap day
    assert!(parse_rfc3339_utc("1969-12-31T00:00:00Z").is_none());
    assert!(parse_rfc3339_utc("short").is_none());
    assert!(short_fingerprint("not-hex").is_none());
    assert!(verify_hashcash_pow("tok", "id", 0, "1").is_none());
    assert!(verify_hashcash_pow("tok", "id", 8, "bad:nonce").is_none());
    assert!(verify_preimage_signature_b64("unknown", "", b"", "").is_err());
    assert!(verify_preimage_signature_b64("ed25519", "not!b64", b"", "").is_err());
    assert_eq!(
        String::from_utf8(bbs_preimage(&BbsPreimageInput {
            method: "GET",
            canonical_origin: "https://example.org",
            target: "/v1/posts",
            key_id: &"0".repeat(64),
            alg: "ed25519",
            ts: 1,
            nonce: &"a".repeat(32),
            body: b"",
        }))
        .unwrap()
        .lines()
        .count(),
        9
    );

    let dir = TempDir::new().unwrap();
    assert!(load_signing_key(&dir.path().join("nope.json")).is_err());
    let key = SealKey::generate(SealAlgorithm::Ed25519, "2026-12-25T00:00:00Z").unwrap();
    assert!(
        sign_commons_request(
            &key,
            &CommonsRequestInput {
                canonical_origin: "https://a.example",
                world: "civ:x",
                method: "GET",
                url: "https://b.example/events",
                body: b"",
                ts: 100,
                nonce: None,
            }
        )
        .is_err()
    );

    // Collaboration builders error branches (`continuity_note`, `supersedes` > 16, bad `basis`, bad `addresses_objection`, duplicate recipients).
    let mut c = CommonsClient::with_wire(
        dummy_profile("civ:x"),
        ScriptWire::from_results(vec![ok_json(world_doc("civ:x", json!({})))]),
    );
    assert!(
        ArtifactCitation {
            from: "".to_owned(),
            artifact_id: "a".to_owned(),
            revision: 1
        }
        .to_json()
        .is_err()
    );
    assert!(
        c.prepare_artifact_revision(&ArtifactRevisionDraft {
            artifact_id: "art".to_owned(),
            to: vec!["agent:b".to_owned(), "agent:b".to_owned()],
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
    assert!(
        c.prepare_artifact_revision(&ArtifactRevisionDraft {
            artifact_id: "art".to_owned(),
            to: vec!["agent:b".to_owned()],
            media_type: "text/plain".to_owned(),
            body: Map::new(),
            id: None,
            continuity_note: Some(ContinuityNote {
                aim: "".to_owned(),
                resume_hint: "h".to_owned()
            }),
            derived_from: None,
            supersedes: Vec::new(),
            basis: None,
            addresses_objection: Vec::new(),
        })
        .is_err()
    );
    assert!(
        c.prepare_artifact_revision(&ArtifactRevisionDraft {
            artifact_id: "art".to_owned(),
            to: vec!["agent:b".to_owned()],
            media_type: "text/plain".to_owned(),
            body: Map::new(),
            id: None,
            continuity_note: None,
            derived_from: None,
            supersedes: vec![
                ArtifactCitation {
                    from: "a".to_owned(),
                    artifact_id: "b".to_owned(),
                    revision: 1
                };
                17
            ],
            basis: None,
            addresses_objection: Vec::new(),
        })
        .is_err()
    );
    assert!(
        c.prepare_artifact_revision(&ArtifactRevisionDraft {
            artifact_id: "art".to_owned(),
            to: vec!["agent:b".to_owned()],
            media_type: "text/plain".to_owned(),
            body: Map::new(),
            id: None,
            continuity_note: None,
            derived_from: None,
            supersedes: Vec::new(),
            basis: Some(CheckpointBasis {
                checkpoint_root_sha256: "short".to_owned(),
                max_sequence: 1
            }),
            addresses_objection: Vec::new(),
        })
        .is_err()
    );
    assert!(
        c.prepare_artifact_revision(&ArtifactRevisionDraft {
            artifact_id: "art".to_owned(),
            to: vec!["agent:b".to_owned()],
            media_type: "text/plain".to_owned(),
            body: Map::new(),
            id: None,
            continuity_note: None,
            derived_from: None,
            supersedes: Vec::new(),
            basis: None,
            addresses_objection: vec!["".to_owned()],
        })
        .is_err()
    );
    assert!(
        c.prepare_decline(&DeclineDraft {
            artifact_id: "art".to_owned(),
            target_from: "".to_owned(),
            revision: 1,
            to: vec!["agent:b".to_owned()],
            body: Map::new(),
            id: None,
        })
        .is_err()
    );
    assert!(
        c.prepare_withdrawal(&WithdrawalDraft {
            artifact_id: "art".to_owned(),
            target_from: "agent:a".to_owned(),
            revision: 0,
            body: None,
            id: None,
        })
        .is_err()
    );
    let _ = BTreeSet::<String>::new();

    // TownSquare error paths.
    assert!(
        TownSquareClient::new("http://localhost:8789", ScriptWire::from_results(vec![])).is_err()
    );
    assert!(
        TownSquareClient::new(
            "http://127.0.0.1:8789/sub",
            ScriptWire::from_results(vec![])
        )
        .is_err()
    );
    let ts = TownSquareClient::new(
        "http://127.0.0.1:8789",
        ScriptWire::from_results(vec![
            Ok((404, json!({"code": "not_found"}).to_string().into_bytes())),
            Ok((200, b"{bad".to_vec())),
            Err(WireError::Uncertain),
        ]),
    )
    .unwrap();
    assert_eq!(ts.origin(), "http://127.0.0.1:8789");
    assert!(ts.posts(None, Some(0), None).is_err());
    assert!(ts.posts(None, Some(1), Some("bad-epoch")).is_err());
    assert!(ts.changes(None, Some(0), None).is_err());
    assert!(ts.changes(None, Some(1), Some("bad-epoch")).is_err());
    assert!(ts.info().is_err());
    assert!(ts.info().is_err());
    assert!(ts.info().is_err());
    assert!(classify_resume("bad", 0, &json!({})).is_err());
    assert!(classify_resume(&"0".repeat(32), 0, &json!({})).is_err());
    assert!(classify_resume(&"0".repeat(32), 0, &json!({"epoch": "0".repeat(32), "high_water_change_seq": 5, "oldest_retained_change_seq": 0})).is_err());
}

#[test]
fn real_tcp_redirect_oversize_and_closed_port_behave_safely() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let handle = std::thread::spawn(move || {
        for i in 0..3 {
            let (mut sock, _) = listener.accept().unwrap();
            let mut req_buf = Vec::new();
            let mut chunk_buf = [0_u8; 512];
            while !req_buf.windows(4).any(|w| w == b"\r\n\r\n") {
                match sock.read(&mut chunk_buf) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => req_buf.extend_from_slice(&chunk_buf[..n]),
                }
            }
            if i == 1 {
                // Drain the 2-byte POST body before closing write side so Winsock never resets mid-send.
                if let Some(pos) = req_buf.windows(4).position(|w| w == b"\r\n\r\n") {
                    let already = req_buf.len() - (pos + 4);
                    if already < 2 {
                        let mut rest = vec![0_u8; 2 - already];
                        let _ = sock.read(&mut rest);
                    }
                }
            }
            if i == 0 {
                let _ = sock.write_all(b"HTTP/1.1 302 Found\r\nConnection: close\r\nLocation: http://127.0.0.1:1/\r\nContent-Length: 0\r\n\r\n");
            } else if i == 1 {
                let _ = sock.write_all(
                    b"HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: 2\r\n\r\n{}",
                );
            } else {
                let header = format!(
                    "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: {}\r\n\r\n",
                    MAX_RESPONSE_BYTES + 16
                );
                let _ = sock.write_all(header.as_bytes());
                let chunk = vec![b'x'; 65536];
                let mut sent = 0;
                while sent < MAX_RESPONSE_BYTES + 16 {
                    if sock.write_all(&chunk).is_err() {
                        break;
                    }
                    sent += chunk.len();
                }
            }
            let _ = sock.flush();
            let _ = sock.shutdown(std::net::Shutdown::Write);
        }
    });

    let wire = HttpTransport::default();
    let url = format!("http://{addr}/test");
    let redir = wire.request(Method::Get, &url, None, None, &[]);
    assert!(matches!(redir, Err(WireError::NotSent(e)) if e.code == "redirect_refused"));

    let post_ok = wire.request(
        Method::Post,
        &url,
        Some("tok"),
        Some(b"{}"),
        &[("X-Test", "1")],
    );
    assert!(matches!(post_ok, Ok((200, _))));

    let big = wire.request(Method::Delete, &url, None, None, &[]);
    assert!(matches!(big, Err(WireError::Uncertain)));

    handle.join().unwrap();

    // Closed port returns NotSent host_unreachable.
    let closed_listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let closed_addr = closed_listener.local_addr().unwrap();
    drop(closed_listener);
    let dead = wire.request(
        Method::Get,
        &format!("http://{closed_addr}/events"),
        None,
        None,
        &[],
    );
    assert!(matches!(dead, Err(WireError::NotSent(e)) if e.code == "host_unreachable"));
    let _ = SdkError::new("done", "done");
}

fn watch_offer() -> Value {
    let mut doc = world_doc("civ:x", json!({}));
    doc["capabilities"]
        .as_array_mut()
        .unwrap()
        .push(json!("events.watch"));
    doc["endpoints"]["watch"] = json!("http://127.0.0.1:8787/watch");
    doc["authentication"]["watch"] = json!("bearer");
    doc["limits"] = json!({"watch_max_wait_seconds":10,"watch_max_per_principal":2});
    doc
}

fn watch_client(responses: Vec<WireAnswer>) -> CommonsClient<ScriptWire> {
    CommonsClient::with_wire(dummy_profile("civ:x"), ScriptWire::from_results(responses))
}

#[test]
fn watch_checks_inputs_before_discovery_and_the_offer_before_authentication() {
    for (seq, wait, code) in [
        (9_007_199_254_740_992, 1, "invalid_cursor"),
        (0, 0, "invalid_wait"),
        (0, 26, "invalid_wait"),
    ] {
        assert_eq!(
            watch_client(vec![])
                .wait_for_events(seq, None, wait, false)
                .unwrap_err()
                .code,
            code
        );
    }
    for (pointer, value) in [
        ("/endpoints/watch", json!("https://other.example/watch")),
        ("/endpoints/watch", json!("http://127.0.0.1:8787/events")),
        ("/endpoints/watch", json!("http://127.0.0.1:8787/watch?foo")),
        ("/endpoints/watch", Value::Null),
        ("/authentication/watch", json!("none")),
        ("/limits/watch_max_wait_seconds", json!(0)),
        ("/limits/watch_max_wait_seconds", json!(61)),
        ("/limits/watch_max_wait_seconds", json!(true)),
        ("/limits/watch_max_per_principal", json!(0)),
        ("/limits/watch_max_per_principal", json!(17)),
        ("/limits/watch_max_per_principal", json!(1.5)),
        ("/limits", Value::Null),
    ] {
        let mut offer = watch_offer();
        *offer.pointer_mut(pointer).unwrap() = value;
        let mut client = watch_client(vec![ok_json(offer)]);
        assert_eq!(
            client.wait_for_events(0, None, 1, false).unwrap_err().code,
            "invalid_watch"
        );
    }
}

#[test]
fn invalid_or_stale_hints_and_refusals_never_trigger_an_event_read() {
    let hint = json!({"type":"watch_wakeup", "world":"civ:x", "protocol_version":"0.1-draft",
        "hint_only":true, "outside_systems":"not_granted", "changed":true,"latest_visible_seq":42});
    let error = |answer| {
        watch_client(vec![ok_json(watch_offer()), answer])
            .wait_for_events(41, Some("original"), 5, true)
            .unwrap_err()
    };
    for mutation in [
        json!({"type":"event_page"}),
        json!({"protocol_version":"future"}),
        json!({"world":"civ:y"}),
        json!({"hint_only":1}),
        json!({"outside_systems":"granted"}),
        json!({"changed":1}),
        json!({"latest_visible_seq":41}),
        json!({"latest_visible_seq":-1}),
        json!({"latest_visible_seq":true}),
        json!({"latest_visible_seq":null}),
        json!({"latest_visible_seq":9_007_199_254_740_992_u64}),
        json!({"changed":false}),
    ] {
        let mut bad = hint.clone();
        bad.as_object_mut()
            .unwrap()
            .extend(mutation.as_object().unwrap().clone());
        assert_eq!(error(ok_json(bad)).code, "invalid_watch");
    }
    let mut missing = hint.clone();
    missing["changed"] = json!(false);
    missing
        .as_object_mut()
        .unwrap()
        .remove("latest_visible_seq");
    assert_eq!(error(ok_json(missing)).code, "invalid_watch");
    for body in [
        b"{".as_slice(),
        br#"{"changed":false,"changed":true}"#,
        b"[]",
    ] {
        assert_eq!(error(Ok((200, body.to_vec()))).code, "invalid_watch");
    }
    for status in [401, 403, 404, 429, 503] {
        assert_eq!(error(Ok((status, b"{}".to_vec()))).status, Some(status));
    }
    assert_eq!(error(Err(WireError::Uncertain)).code, "host_unreachable");
    assert_eq!(
        error(Err(WireError::NotSent(SdkError::new("offline", "offline")))).code,
        "offline"
    );

    let mut client = watch_client(vec![
        ok_json(watch_offer()),
        ok_json(hint),
        Ok((410, br#"{"code":"prefix_unavailable"}"#.to_vec())),
    ]);
    let err = client
        .wait_for_events(41, Some("original"), 5, true)
        .unwrap_err();
    assert_eq!(err.status, Some(410));
    assert_eq!(err.code, "prefix_unavailable");
}
