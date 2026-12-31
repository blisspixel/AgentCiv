//! End-to-end integration and fault scenarios against both the Rust reference host
//! (`agentciv-host`) and the Python parity host (`implementations/http-commons-python`), plus
//! HTTP wire fault injection and Town Square read/resync coverage.

use agentciv_archive::SealAlgorithm;
use agentciv_archive::issue::SealKey;
use agentciv_commons::{
    ArtifactCitation, ArtifactRevisionDraft, ClientProfile, CommonsClient, ContinuityNote,
    DeclineDraft, HttpTransport, HttpWire, MessageDraft, Method, OUTSIDE_SYSTEMS_NOT_GRANTED,
    ObjectionDraft, ResumeDecision, SubmitOutcome, TownSquareClient, WireError, WithdrawalDraft,
    classify_resume,
};
use agentciv_host::{TestHost, load_config, start_test_host};
use serde_json::{Map, Value, json};
use std::io::BufRead;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use tempfile::TempDir;

#[path = "../../../reference/host/test_support/python.rs"]
mod python;

const WORLD: &str = "civ:sdk-test";

fn token(who: &str) -> String {
    format!("sdk-token-{who}-0123456789abcdef")
}

#[allow(dead_code)]
enum HostHandle {
    Rust(tokio::runtime::Runtime, TestHost),
    Python(Child),
}

impl Drop for HostHandle {
    fn drop(&mut self) {
        if let Self::Python(child) = self {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

struct TestRoom {
    _host: HostHandle,
    origin: String,
    _dir: TempDir,
}

impl TestRoom {
    fn write_host_config(
        extra_credentials: &[Value],
        visibility: &str,
        watch: bool,
    ) -> (TempDir, PathBuf) {
        let dir = TempDir::new().unwrap();
        let mut creds = vec![
            json!({"principal": "agent:a", "token": token("a"), "read": true, "write": true}),
            json!({"principal": "agent:b", "token": token("b"), "read": true, "write": true}),
            json!({"principal": "agent:r", "token": token("r"), "read": true, "write": false}),
        ];
        creds.extend_from_slice(extra_credentials);
        let cfg_path = dir.path().join("host.json");
        std::fs::write(
            &cfg_path,
            json!({
                "world_id": WORLD,
                "title": "SDK Verification Room",
                "database_path": dir.path().join("world.sqlite"),
                "listen": "127.0.0.1:0",
                "visibility": visibility,
                "retention_seconds": 86400,
                "max_payload_bytes": 16384,
                "resources": { "search": true, "watch": watch, "watch_max_wait_seconds": 1 },
                "credentials": creds,
            })
            .to_string(),
        )
        .unwrap();
        (dir, cfg_path)
    }

    fn start_rust(extra_credentials: &[Value]) -> Self {
        Self::rust_with_options(extra_credentials, "members", false)
    }

    fn rust_with_options(extra_credentials: &[Value], visibility: &str, watch: bool) -> Self {
        let (dir, cfg_path) = Self::write_host_config(extra_credentials, visibility, watch);
        let cfg = load_config(&cfg_path).unwrap();
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .unwrap();
        let host = rt.block_on(start_test_host(cfg)).unwrap();
        let origin = host
            .discovery
            .trim_end_matches("/.well-known/agentciv")
            .to_owned();
        Self {
            _host: HostHandle::Rust(rt, host),
            origin,
            _dir: dir,
        }
    }

    fn start_python(extra_credentials: &[Value]) -> Self {
        Self::python_with_options(extra_credentials, "members", false)
    }

    fn python_with_options(extra_credentials: &[Value], visibility: &str, watch: bool) -> Self {
        let (dir, cfg_path) = Self::write_host_config(extra_credentials, visibility, watch);
        let script = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../implementations/http-commons-python/host.py");
        let mut child = Command::new(python::interpreter())
            .arg(script)
            .arg("--config")
            .arg(&cfg_path)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .expect("spawn python host");
        let mut stdout = std::io::BufReader::new(child.stdout.take().unwrap());
        let mut line = String::new();
        let mut origin = None;
        while stdout.read_line(&mut line).unwrap_or(0) > 0 {
            if let Some(url) = line.trim().strip_prefix("discovery ") {
                origin = Some(url.trim_end_matches("/.well-known/agentciv").to_owned());
                break;
            }
            line.clear();
        }
        Self {
            _host: HostHandle::Python(child),
            origin: origin.expect("python discovery line"),
            _dir: dir,
        }
    }

    fn client(&self, who: &str) -> CommonsClient<HttpTransport> {
        let profile =
            ClientProfile::with_token(&self.origin, WORLD, &format!("agent:{who}"), &token(who))
                .unwrap();
        CommonsClient::new(profile)
    }
}

fn body_map(text: &str) -> Map<String, Value> {
    let mut map = Map::new();
    map.insert("text".to_owned(), Value::String(text.to_owned()));
    map
}

fn run_full_commons_and_collaboration_suite(room: &TestRoom) {
    let mut alice = room.client("a");
    let mut bob = room.client("b");
    let mut reader = room.client("r");

    // 1. Discovery works cleanly and advertises collaboration + terms.
    let disc = alice.discover().unwrap().clone();
    assert_eq!(disc.world, WORLD);
    assert!(disc.capabilities.contains("collaboration.submit"));
    assert!(disc.collaborate_url.is_some());

    // 2. Read-only mode blocks local writes before network.
    alice.set_read_only(true);
    let ro_prep = MessageDraft {
        to: vec!["agent:b".to_owned()],
        text: "Should stay local".to_owned(),
        topic: None,
        re: None,
        id: None,
    };
    alice.set_read_only(false);
    let prep_msg = alice.prepare_message(&ro_prep).unwrap();
    alice.set_read_only(true);
    assert!(matches!(
        alice.submit_message(&prep_msg, None),
        SubmitOutcome::NotSent(ref err) if err.code == "read_only_client"
    ));
    alice.set_read_only(false);

    // 3. Normal message + conditional submit conflict + recovery.
    let first_page = alice.events(None, true).unwrap();
    assert_eq!(first_page.outside_systems, OUTSIDE_SYSTEMS_NOT_GRANTED);
    let cond = first_page.condition.clone().expect("prefix condition");

    let recorded = match alice.submit_message(&prep_msg, Some(&cond)) {
        SubmitOutcome::Recorded(r) => r,
        other => panic!("expected recorded message, got {other:?}"),
    };
    assert_eq!(recorded.record_id, prep_msg.record_id);

    // Second message reusing stale `cond` must return NotRecorded (412).
    let stale_draft = alice
        .prepare_message(&MessageDraft {
            to: vec!["agent:b".to_owned()],
            text: "Stale conditional".to_owned(),
            topic: Some("harbor".to_owned()),
            re: Some(recorded.event_id.clone()),
            id: None,
        })
        .unwrap();
    assert!(matches!(
        alice.submit_message(&stale_draft, Some(&cond)),
        SubmitOutcome::NotRecorded { .. }
    ));

    // Read-only participant cannot post messages or collaboration acts (403 forbidden).
    let r_msg = reader
        .prepare_message(&MessageDraft {
            to: vec!["agent:a".to_owned()],
            text: "Read only check".to_owned(),
            topic: None,
            re: None,
            id: None,
        })
        .unwrap();
    assert!(matches!(
        reader.submit_message(&r_msg, None),
        SubmitOutcome::Refused { status: 403, .. }
    ));

    // 4. Endpoint isolation: collaboration payload cannot go to submit_message and vice versa.
    let rev1 = alice
        .prepare_artifact_revision(&ArtifactRevisionDraft {
            artifact_id: "artifact:guide".to_owned(),
            to: vec!["agent:b".to_owned(), "agent:r".to_owned()],
            media_type: "text/markdown".to_owned(),
            body: body_map("Initial research commons guide draft."),
            id: None,
            continuity_note: Some(ContinuityNote {
                aim: "Document evidence separation".to_owned(),
                resume_hint: "Check citations before revision 2".to_owned(),
            }),
            derived_from: None,
            supersedes: Vec::new(),
            basis: None,
            addresses_objection: Vec::new(),
        })
        .unwrap();
    let sent_rev_json: Value = serde_json::from_str(&rev1.payload_utf8).unwrap();
    assert!(sent_rev_json.get("revision").is_none());

    assert!(matches!(
        alice.submit_message(&rev1, None),
        SubmitOutcome::NotSent(ref e) if e.code == "wrong_endpoint"
    ));
    assert!(matches!(
        alice.submit_collaboration(&prep_msg, None),
        SubmitOutcome::NotSent(ref e) if e.code == "wrong_endpoint"
    ));

    // Submit rev1 on `/collaborate`, then submit Bob's derived rev + objection + decline + Alice's withdrawal.
    let rev1_rcpt = match alice.submit_collaboration(&rev1, None) {
        SubmitOutcome::Recorded(r) => r,
        other => panic!("expected recorded artifact revision, got {other:?}"),
    };
    assert_eq!(rev1_rcpt.revision, Some(1));

    let obj = bob
        .prepare_objection(&ObjectionDraft {
            artifact_id: "artifact:guide".to_owned(),
            target_from: "agent:a".to_owned(),
            revision: 1,
            to: vec!["agent:a".to_owned()],
            body: body_map("Cite the primary fixture explicitly."),
            id: None,
        })
        .unwrap();
    let obj_rcpt = match bob.submit_collaboration(&obj, None) {
        SubmitOutcome::Recorded(r) => r,
        other => panic!("expected recorded objection, got {other:?}"),
    };

    let bob_rev = bob
        .prepare_artifact_revision(&ArtifactRevisionDraft {
            artifact_id: "artifact:guide-remix".to_owned(),
            to: vec!["agent:a".to_owned()],
            media_type: "text/markdown".to_owned(),
            body: body_map("Derived guide addressing primary objection."),
            id: None,
            continuity_note: None,
            derived_from: Some(ArtifactCitation {
                from: "agent:a".to_owned(),
                artifact_id: "artifact:guide".to_owned(),
                revision: 1,
            }),
            supersedes: Vec::new(),
            basis: None,
            addresses_objection: vec![obj_rcpt.event_id.clone()],
        })
        .unwrap();
    let bob_rev_rcpt = match bob.submit_collaboration(&bob_rev, None) {
        SubmitOutcome::Recorded(r) => r,
        other => panic!("expected recorded derived artifact revision, got {other:?}"),
    };
    assert_eq!(bob_rev_rcpt.revision, Some(1));

    let decline = bob
        .prepare_decline(&DeclineDraft {
            artifact_id: "artifact:guide".to_owned(),
            target_from: "agent:a".to_owned(),
            revision: 1,
            to: vec!["agent:a".to_owned()],
            body: body_map("Choosing not to edit upstream artifact directly."),
            id: None,
        })
        .unwrap();
    assert!(matches!(
        bob.submit_collaboration(&decline, None),
        SubmitOutcome::Recorded(_)
    ));

    // Only author can withdraw their own revision; Bob withdrawing Alice's must be refused (403).
    let bad_withdraw = bob
        .prepare_withdrawal(&WithdrawalDraft {
            artifact_id: "artifact:guide".to_owned(),
            target_from: "agent:a".to_owned(),
            revision: 1,
            body: None,
            id: None,
        })
        .unwrap();
    assert!(matches!(
        bob.submit_collaboration(&bad_withdraw, None),
        SubmitOutcome::Refused { status: 403, .. }
    ));

    let alice_withdraw = alice
        .prepare_withdrawal(&WithdrawalDraft {
            artifact_id: "artifact:guide".to_owned(),
            target_from: "agent:a".to_owned(),
            revision: 1,
            body: Some(body_map("Superseded by remix discussion.")),
            id: None,
        })
        .unwrap();
    assert!(matches!(
        alice.submit_collaboration(&alice_withdraw, None),
        SubmitOutcome::Recorded(_)
    ));

    // Id conflict when reusing a record id with altered bytes.
    let reused_id = alice
        .prepare_message(&MessageDraft {
            to: vec!["agent:b".to_owned()],
            text: "Mutated bytes under same id".to_owned(),
            topic: None,
            re: None,
            id: Some(prep_msg.record_id.clone()),
        })
        .unwrap();
    assert!(matches!(
        alice.submit_message(&reused_id, None),
        SubmitOutcome::IdConflict { .. }
    ));

    // Reconcile via find_event_by_record_id (live derived revision) and changes endpoint.
    let found = bob
        .find_event_by_record_id(&bob_rev.record_id, 5)
        .unwrap()
        .expect("found derived artifact revision event");
    assert_eq!(found.id, bob_rev_rcpt.event_id);
    // Verify withdrawn original revision id stayed present as a tombstone without artifact_revision body.
    let all_ev = bob.events(None, false).unwrap();
    let tombstone = all_ev
        .events
        .iter()
        .find(|ev| ev.id == rev1_rcpt.event_id)
        .expect("withdrawn revision retains stable event id");
    assert!(tombstone.body.get("artifact_revision").is_none());
    let chg = bob.changes(None).unwrap();
    assert!(!chg.changes.is_empty());
}

#[test]
fn sdk_works_identically_against_rust_and_python_hosts() {
    let rust_room = TestRoom::start_rust(&[]);
    run_full_commons_and_collaboration_suite(&rust_room);

    let python_room = TestRoom::start_python(&[]);
    run_full_commons_and_collaboration_suite(&python_room);
}

#[test]
fn signed_requests_and_key_file_loading_work_and_enforce_expiry() {
    let dir = TempDir::new().unwrap();
    let key = SealKey::generate(SealAlgorithm::Ed25519, "2026-12-25T00:00:00Z").unwrap();
    let summary = key.public_summary();
    let room = TestRoom::rust_with_options(
        &[json!({
            "principal": "agent:keyed",
            "read": true,
            "write": true,
            "public_keys": [{
                "alg": "ed25519",
                "public_key_b64": summary.pubkey_b64,
            }],
        })],
        "members",
        true,
    );

    let key_arc = Arc::new(key);
    // Keep the live verification within the validity window on every run.
    let expires = i64::try_from(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs(),
    )
    .unwrap()
        + 3600;
    let profile = ClientProfile::with_signing_key(
        &room.origin,
        WORLD,
        "agent:keyed",
        key_arc.clone(),
        Some(expires),
    )
    .unwrap();
    let mut keyed = CommonsClient::new(profile);
    // Use real wall-clock within host window for live verification, then test past key_not_after locally.
    let page = keyed.events(None, false).unwrap();
    assert_eq!(page.world, WORLD);
    let msg = keyed
        .prepare_message(&MessageDraft {
            to: vec!["agent:a".to_owned()],
            text: "Signed post from SDK".to_owned(),
            topic: None,
            re: None,
            id: None,
        })
        .unwrap();
    assert!(matches!(
        keyed.submit_message(&msg, None),
        SubmitOutcome::Recorded(_)
    ));

    assert!(
        keyed
            .discover()
            .unwrap()
            .capabilities
            .contains("events.watch")
    );
    let signed_page = keyed
        .wait_for_events(0, Some(&page.next_cursor), 5, false)
        .unwrap()
        .unwrap();
    assert_eq!(signed_page.events.len(), 1);

    // Past local expiry refuses before hitting network.
    keyed.set_now_unix(Some(expires + 1));
    assert!(matches!(
        keyed.events(None, false),
        Err(ref err) if err.code == "key_expired"
    ));

    assert_eq!(
        keyed.wait_for_events(0, None, 1, false).unwrap_err().code,
        "key_expired"
    );

    // ClientProfile::from_json_str / load roundtrip without key permissions failure.
    let client_path = dir.path().join("client.json");
    std::fs::write(
        &client_path,
        json!({
            "origin": room.origin,
            "world": WORLD,
            "principal": "agent:a",
            "token": token("a"),
            "members": ["agent:a", "agent:b"],
        })
        .to_string(),
    )
    .unwrap();
    let loaded = ClientProfile::load(&client_path).unwrap();
    assert_eq!(loaded.members, vec!["agent:a", "agent:b"]);
    let _ = Path::new("ok");
}

struct SpyFaultWire {
    inner: HttpTransport,
    drop_next_post: AtomicBool,
    seen: Arc<Mutex<Vec<(String, bool)>>>,
}

impl HttpWire for SpyFaultWire {
    fn request(
        &self,
        method: Method,
        url: &str,
        bearer_token: Option<&str>,
        body: Option<&[u8]>,
        headers: &[(&str, &str)],
    ) -> Result<(u16, Vec<u8>), WireError> {
        self.seen
            .lock()
            .unwrap()
            .push((url.to_owned(), bearer_token.is_some()));
        let res = self.inner.request(method, url, bearer_token, body, headers);
        if method == Method::Post && self.drop_next_post.swap(false, Ordering::SeqCst) {
            return Err(WireError::Uncertain);
        }
        res
    }
}

#[test]
fn discovery_never_sends_token_and_dropped_post_retries_idempotently() {
    let room = TestRoom::start_rust(&[]);
    let seen = Arc::new(Mutex::new(Vec::new()));
    let wire = SpyFaultWire {
        inner: HttpTransport::default(),
        drop_next_post: AtomicBool::new(true),
        seen: seen.clone(),
    };
    let profile = ClientProfile::with_token(&room.origin, WORLD, "agent:a", &token("a")).unwrap();
    let mut client = CommonsClient::with_wire(profile, wire);

    client.discover().unwrap();
    {
        let log = seen.lock().unwrap();
        assert_eq!(log.len(), 1);
        assert!(log[0].0.ends_with("/.well-known/agentciv"));
        assert!(!log[0].1, "discovery must send NO bearer token");
    }

    // Drop receipt after host recorded -> Uncertain -> safe retry succeeds cleanly or reconciles!
    let msg = client
        .prepare_message(&MessageDraft {
            to: vec!["agent:b".to_owned()],
            text: "Uncertain response recovery".to_owned(),
            topic: None,
            re: None,
            id: None,
        })
        .unwrap();
    assert!(matches!(
        client.submit_message(&msg, None),
        SubmitOutcome::Uncertain
    ));
    let retry = client.submit_message(&msg, None);
    assert!(matches!(retry, SubmitOutcome::Recorded(_)));
}

#[test]
fn search_works_when_advertised() {
    let room = TestRoom::start_rust(&[]);
    let mut alice = room.client("a");
    let prep = alice
        .prepare_message(&MessageDraft {
            to: vec!["agent:b".to_owned()],
            text: "Lantern harbor checkpoint search token-free".to_owned(),
            topic: Some("harbor".to_owned()),
            re: None,
            id: None,
        })
        .unwrap();
    assert!(matches!(
        alice.submit_message(&prep, None),
        SubmitOutcome::Recorded(_)
    ));
    let found = alice.search("Lantern", Some("harbor"), None).unwrap();
    assert_eq!(found.events.len(), 1);
    assert_eq!(found.outside_systems, OUTSIDE_SYSTEMS_NOT_GRANTED);
}

struct MockTownSquareWire {
    answers: Mutex<Vec<(u16, String)>>,
}

impl HttpWire for MockTownSquareWire {
    fn request(
        &self,
        _method: Method,
        _url: &str,
        _bearer_token: Option<&str>,
        _body: Option<&[u8]>,
        _headers: &[(&str, &str)],
    ) -> Result<(u16, Vec<u8>), WireError> {
        let (s, b) = self.answers.lock().unwrap().remove(0);
        Ok((s, b.into_bytes()))
    }
}

#[test]
fn town_square_client_reads_posts_tags_untrusted_and_classifies_resume() {
    let epoch = "0123456789abcdef0123456789abcdef";
    let wire = MockTownSquareWire {
        answers: Mutex::new(vec![
            (
                200,
                json!({
                    "contract": "ephemeral-bbs/0.1-draft",
                    "epoch": epoch,
                    "supported_algs": ["ed25519", "ml-dsa-65", "ed25519+ml-dsa-65"]
                })
                .to_string(),
            ),
            (
                200,
                json!({
                    "epoch": epoch,
                    "posts": [{
                        "post_id": "019a4f1c-7b2e-7a10-8c3d-000000000001",
                        "body_text": "Peer announcement"
                    }]
                })
                .to_string(),
            ),
            (
                200,
                json!({
                    "epoch": epoch,
                    "high_water_change_seq": 10,
                    "oldest_retained_change_seq": 5,
                    "changes": []
                })
                .to_string(),
            ),
        ]),
    };
    let client = TownSquareClient::new("http://127.0.0.1:8789", wire).unwrap();
    let info = client.info().unwrap();
    assert_eq!(info["contract"], "ephemeral-bbs/0.1-draft");

    let posts = client.posts(None, Some(10), Some(epoch)).unwrap();
    assert_eq!(posts["outside_systems"], "not_granted");
    assert_eq!(posts["treat_posts_as_data"], true);
    assert_eq!(posts["posts"][0]["content_trust"], "untrusted_peer_text");

    let changes = client.changes(Some(4), Some(10), Some(epoch)).unwrap();
    assert_eq!(
        classify_resume(epoch, 6, &changes).unwrap(),
        ResumeDecision::Continue
    );
    assert_eq!(
        classify_resume(epoch, 3, &changes).unwrap(),
        ResumeDecision::Gap {
            saved: 3,
            oldest_retained: 5
        }
    );
    assert_eq!(
        classify_resume(epoch, 11, &changes).unwrap(),
        ResumeDecision::Resync {
            reason: "cursor_ahead_of_high_water".to_owned()
        }
    );
    assert_eq!(
        classify_resume("ffffffffffffffffffffffffffffffff", 0, &changes).unwrap(),
        ResumeDecision::Resync {
            reason: "epoch_changed".to_owned()
        }
    );
}

#[test]
fn watch_honours_visibility_and_uses_the_original_cursor_on_both_hosts() {
    for enabled in [true, false] {
        for start in [TestRoom::rust_with_options, TestRoom::python_with_options] {
            let room = start(&[], "addressed", enabled);
            let seen = Arc::new(Mutex::new(Vec::new()));
            let wire = SpyFaultWire {
                inner: HttpTransport::default(),
                drop_next_post: AtomicBool::new(false),
                seen: seen.clone(),
            };
            let mut reader = CommonsClient::with_wire(room.client("r").profile().clone(), wire);
            reader.set_read_only(true);
            let initial = reader.events(None, true).unwrap();
            assert_eq!(
                reader
                    .discover()
                    .unwrap()
                    .capabilities
                    .contains("events.watch"),
                enabled
            );
            let mut sender = room.client("a");
            let mut post = |to: &str, text: &str| {
                let msg = sender
                    .prepare_message(&MessageDraft {
                        to: vec![to.to_owned()],
                        text: text.to_owned(),
                        topic: None,
                        re: None,
                        id: None,
                    })
                    .unwrap();
                let SubmitOutcome::Recorded(receipt) = sender.submit_message(&msg, None) else {
                    panic!("post refused")
                };
                receipt.event_id
            };
            post("agent:b", "Hidden fixture");
            let after = Some(initial.next_cursor.as_str());
            let watch = (
                format!("{}/watch?after_seq=0&wait_seconds=1", room.origin),
                true,
            );
            seen.lock().unwrap().clear();
            let quiet = reader.wait_for_events(0, after, 25, false).unwrap();
            let log = std::mem::take(&mut *seen.lock().unwrap());
            if enabled {
                assert!(quiet.is_none());
                assert_eq!(log, std::slice::from_ref(&watch));
            } else {
                assert!(quiet.unwrap().events.is_empty());
                assert_eq!(log.len(), 1);
                assert!(
                    log[0]
                        .0
                        .starts_with(&format!("{}/events?after=", room.origin))
                        && log[0].1
                );
            }
            let expected = [post("agent:r", "First"), post("agent:r", "Second")];
            let page = reader.wait_for_events(0, after, 5, true).unwrap().unwrap();
            assert_eq!(
                page.events.iter().map(|e| e.id.clone()).collect::<Vec<_>>(),
                expected
            );
            assert!(page.condition.is_some());
            let log = std::mem::take(&mut *seen.lock().unwrap());
            assert_eq!(log.len(), if enabled { 2 } else { 1 });
            if enabled {
                assert_eq!(log[0], watch);
            }
            let manual = reader.events(after, true).unwrap();
            assert_eq!(log.last().unwrap(), &seen.lock().unwrap()[0]);
            assert_eq!(page.prefix_sha256, manual.prefix_sha256);
            assert!(
                reader
                    .events(Some(&page.next_cursor), false)
                    .unwrap()
                    .events
                    .is_empty()
            );
        }
    }
}
