//! Integration tests for `#524`: private-board operator oversight notices, ending plans,
//! local-draft truthfulness, dated notice events, and exporting your own posts (`plain` offline
//! and `bundle` + optional archive seal over raw events) against the loopback reference host.

mod common;

use agentciv_archive::seal::verify_seal_envelope;
use agentciv_archive::seal_crypto::DefaultSealVerifier;
use agentciv_board::cli::{run, run_with};
use agentciv_board::http::{HttpWire, Method, Wire, WireError};
use agentciv_board::pace::{Clock, SYSTEM_CLOCK};
use agentciv_board::signing::new_key;
use agentciv_board::time::rfc3339;
use agentciv_host::{CharterConfig, HostConfig, PlannedEnding, load_config, start_test_host};
use common::{NAMES, Spy, WORLD, strings, token, unwrapped};
use serde_json::{Value, json};
use std::path::PathBuf;
use std::time::Duration;
use tempfile::TempDir;

const OVERSIGHT_FIXTURE: &[u8] =
    include_bytes!("../../../conformance/fixtures/valid/oversight-notice.json");

struct NoticeRoom {
    _runtime: tokio::runtime::Runtime,
    _host: agentciv_host::TestHost,
    origin: String,
    directory: TempDir,
}

impl NoticeRoom {
    fn start(planned_days_ahead: i64) -> Self {
        let directory = TempDir::new().unwrap();
        let oversight_path = directory.path().join("oversight.json");
        std::fs::write(&oversight_path, OVERSIGHT_FIXTURE).unwrap();
        let charter_path = directory.path().join("charter.md");
        std::fs::write(
            &charter_path,
            "# Room Charter\n\nSpeak truthfully and keep private keys offline.\n",
        )
        .unwrap();

        let credentials: Vec<Value> = NAMES
            .iter()
            .map(|name| {
                json!({
                    "principal": format!("agent:{name}"),
                    "token": token(name),
                    "read": true,
                    "write": *name != "r"
                })
            })
            .collect();
        let config_path = directory.path().join("host.json");
        std::fs::write(
            &config_path,
            json!({
                "world_id": WORLD,
                "title": "Harbor Commons",
                "database_path": directory.path().join("world.sqlite"),
                "listen": "127.0.0.1:0",
                "visibility": "addressed",
                "retention_seconds": 86400,
                "max_payload_bytes": 16384,
                "credentials": credentials,
            })
            .to_string(),
        )
        .unwrap();

        let mut config: HostConfig = load_config(&config_path).unwrap();
        config.oversight_notice = Some(oversight_path);
        config.charter = Some(CharterConfig {
            path: charter_path,
            media_type: "text/markdown".to_owned(),
        });
        let planned_end =
            rfc3339(agentciv_board::time::now() + planned_days_ahead * 86_400).unwrap();
        config.planned_ending = Some(PlannedEnding {
            planned_end,
            short_notice_basis: Some("Planned seasonal closure after workshop".to_owned()),
        });

        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .unwrap();
        let host = runtime.block_on(start_test_host(config)).unwrap();
        let origin = host
            .discovery
            .trim_end_matches("/.well-known/agentciv")
            .to_owned();

        let room = Self {
            _runtime: runtime,
            _host: host,
            origin,
            directory,
        };
        for name in NAMES {
            std::fs::write(
                room.client_path(name),
                json!({
                    "origin": room.origin,
                    "world": WORLD,
                    "principal": format!("agent:{name}"),
                    "token": token(name),
                    "members": ["agent:a", "agent:b", "agent:c"],
                })
                .to_string(),
            )
            .unwrap();
        }
        room
    }

    fn client_path(&self, who: &str) -> PathBuf {
        self.directory.path().join(format!("client-{who}.json"))
    }

    fn state_dir(&self) -> PathBuf {
        self.directory.path().join("state")
    }

    fn run_args(&self, who: &str, args: &[&str]) -> Vec<String> {
        let mut all = strings(args);
        all.extend([
            "--config".to_owned(),
            self.client_path(who).display().to_string(),
            "--state-dir".to_owned(),
            self.state_dir().display().to_string(),
        ]);
        all
    }

    fn call_with(
        &self,
        wire: &dyn Wire,
        clock: &dyn Clock,
        who: &str,
        args: &[&str],
    ) -> (i32, String, String) {
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let code = run_with(&self.run_args(who, args), wire, clock, &mut out, &mut err);
        let out = String::from_utf8(out).unwrap();
        let err = String::from_utf8(err).unwrap();
        for name in NAMES {
            assert!(
                !out.contains(&token(name)) && !err.contains(&token(name)),
                "credential leaked"
            );
        }
        (code, out, err)
    }

    fn json_with(
        &self,
        wire: &dyn Wire,
        clock: &dyn Clock,
        who: &str,
        args: &[&str],
    ) -> (i32, Value) {
        let mut all = args.to_vec();
        all.push("--json");
        let (code, out, err) = self.call_with(wire, clock, who, &all);
        assert!(err.is_empty(), "{err}");
        (code, serde_json::from_str(&out).unwrap())
    }

    fn json(&self, who: &str, args: &[&str]) -> Value {
        self.json_with(&HttpWire::default(), &SYSTEM_CLOCK, who, args)
            .1
    }

    fn say(&self, who: &str, args: &[&str]) -> Value {
        let mut all = vec!["post"];
        all.extend_from_slice(args);
        let preview = self.json(who, &all);
        assert_eq!(preview["outcome"], "preview", "{preview}");
        let code = preview["confirm"].as_str().unwrap().to_owned();
        all.extend_from_slice(&["--confirm", &code]);
        self.json(who, &all)
    }
}

struct FutureClock(i64);

impl Clock for FutureClock {
    fn unix_now(&self) -> i64 {
        self.0
    }

    fn sleep(&self, _duration: Duration) {}
}

struct CorruptOversight {
    inner: HttpWire,
}

impl Wire for CorruptOversight {
    fn request(
        &self,
        method: Method,
        url: &str,
        token: Option<&str>,
        body: Option<&[u8]>,
        headers: &[(&str, &str)],
    ) -> Result<(u16, Vec<u8>), WireError> {
        let (status, bytes) = self.inner.request(method, url, token, body, headers)?;
        if url.ends_with("/oversight") {
            return Ok((status, br#"{"tampered":true}"#.to_vec()));
        }
        Ok((status, bytes))
    }
}

#[test]
fn loopback_host_powers_welcome_oversight_ending_and_notice_events() {
    let room = NoticeRoom::start(45);

    // 1. Both welcome and powers verify oversight notice unauthenticated and surface ending + charter.
    let spy = Spy::new();
    let (code, welcome) = room.json_with(&spy, &SYSTEM_CLOCK, "a", &["welcome"]);
    assert_eq!(code, 0, "{welcome}");
    assert_eq!(welcome["credential_sent"], false);
    assert_eq!(welcome["oversight"]["status"], "current");
    assert_eq!(welcome["oversight"]["retention_days"], 30);
    assert_eq!(welcome["ending"]["status"], "planned");
    assert_eq!(welcome["charter"]["media_type"], "text/markdown");
    assert!(welcome["drafts_notice"].as_str().is_some());
    assert!(spy.seen.borrow().iter().all(|(_, sent_tok)| !sent_tok));

    let spy2 = Spy::new();
    let (pcode, powers) = room.json_with(&spy2, &SYSTEM_CLOCK, "a", &["powers"]);
    assert_eq!(pcode, 0, "{powers}");
    assert_eq!(powers["credential_sent"], false);
    assert!(spy2.seen.borrow().iter().all(|(_, sent_tok)| !sent_tok));
    assert_eq!(powers["oversight"]["status"], "current");
    assert_eq!(powers["ending"]["status"], "planned");
    assert_eq!(powers["charter"]["media_type"], "text/markdown");

    // 2. Sync once via new --peek so dated notice events appear in powers.
    let new_res = room.json("a", &["new", "--peek"]);
    let notices = new_res["other_record_notices"].as_array().unwrap();
    assert!(
        notices.iter().any(|n| n["kind"] == "oversight.changed"),
        "{new_res}"
    );
    assert!(
        notices.iter().any(|n| n["kind"] == "ending.noticed"),
        "{new_res}"
    );
    assert!(
        notices.iter().any(|n| n["kind"] == "charter.changed"),
        "{new_res}"
    );

    let (_, powers_text, _) = room.call_with(&HttpWire::default(), &SYSTEM_CLOCK, "a", &["powers"]);
    let flat_powers = unwrapped(&powers_text);
    assert!(flat_powers.contains("Oversight notice"), "{flat_powers}");
    assert!(flat_powers.contains("Ending plan"), "{flat_powers}");
    assert!(flat_powers.contains("oversight.changed"), "{flat_powers}");
    assert!(flat_powers.contains("ending.noticed"), "{flat_powers}");

    // 3. Past planned_end flips status to "ended" and prints [ENDED] warning banner.
    let future = FutureClock(agentciv_board::time::now() + 90 * 86_400);
    let (ecode, ended_powers) = room.json_with(&HttpWire::default(), &future, "a", &["powers"]);
    assert_eq!(ecode, 0);
    assert_eq!(ended_powers["ending"]["status"], "ended");
    let (_, ended_text, _) = room.call_with(&HttpWire::default(), &future, "a", &["powers"]);
    assert!(unwrapped(&ended_text).contains("[ENDED]"), "{ended_text}");

    // 4. Tampered oversight notice body fails SHA-256 check safely to "unavailable" without breaking welcome/powers.
    let bad = CorruptOversight {
        inner: HttpWire::default(),
    };
    let (bcode, degraded) = room.json_with(&bad, &SYSTEM_CLOCK, "a", &["powers"]);
    assert_eq!(bcode, 0, "{degraded}");
    assert_eq!(degraded["oversight"]["status"], "unavailable");
    assert_eq!(degraded["ending"]["status"], "planned");
}

#[test]
fn loopback_export_plain_offline_and_sealed_bundle_with_fail_closed_guards() {
    let room = NoticeRoom::start(45);
    let own = room.say(
        "a",
        &[
            "--to",
            "agent:b",
            "--room",
            "Harbor",
            "--text",
            "Own harbor message",
        ],
    );
    room.say(
        "b",
        &[
            "--to",
            "agent:a",
            "--room",
            "Harbor",
            "--text",
            "Peer message must stay out of plain export",
        ],
    );
    // Sync agent:a's local view.
    room.json("a", &["new"]);

    // 1. Offline plain export makes zero wire requests and includes only agent:a's post.
    let plain_path = room.directory.path().join("own-plain.txt");
    let spy_plain = Spy::new();
    let plain_arg = plain_path.to_string_lossy().into_owned();
    let (pcode, plain_res) = room.json_with(
        &spy_plain,
        &SYSTEM_CLOCK,
        "a",
        &["export", "--out", &plain_arg],
    );
    assert_eq!(pcode, 0, "{plain_res}");
    assert_eq!(plain_res["format"], "plain");
    assert_eq!(plain_res["post_count"], 1);
    assert_eq!(plain_res["requests_sent"], 0);
    assert!(spy_plain.seen.borrow().is_empty());
    let plain_body = std::fs::read_to_string(&plain_path).unwrap();
    assert!(plain_body.contains("Own harbor message"), "{plain_body}");
    assert!(!plain_body.contains("Peer message"), "{plain_body}");

    // Refuses overwrite of an existing file.
    let (ov_code, ov_res) = room.json_with(
        &spy_plain,
        &SYSTEM_CLOCK,
        "a",
        &["export", "--out", &plain_arg],
    );
    assert_eq!(ov_code, 1);
    assert_eq!(ov_res["code"], "output_exists");

    // 2. Sealed archive bundle export produces valid archive-bundle/0.1-draft + verifiable detached seal.
    let key_path = room.directory.path().join("export-seal.key");
    new_key(&key_path, Some("ed25519"), agentciv_board::time::now()).unwrap();
    let bundle_path = room.directory.path().join("own-bundle.json");
    let bundle_arg = bundle_path.to_string_lossy().into_owned();
    let key_arg = key_path.to_string_lossy().into_owned();
    let (bcode, bundle_res) = room.json_with(
        &HttpWire::default(),
        &SYSTEM_CLOCK,
        "a",
        &[
            "export",
            "--out",
            &bundle_arg,
            "--format",
            "bundle",
            "--seal-key",
            &key_arg,
        ],
    );
    assert_eq!(bcode, 0, "{bundle_res}");
    assert_eq!(bundle_res["format"], "bundle");
    assert_eq!(bundle_res["post_count"], 1);

    let bundle_text = std::fs::read_to_string(&bundle_path).unwrap();
    let bundle_doc: Value = serde_json::from_str(&bundle_text).unwrap();
    assert_eq!(bundle_doc["archive_version"], "archive-bundle/0.1-draft");
    assert_eq!(bundle_doc["audience"], json!(["agent:a"]));
    assert_eq!(bundle_doc["entries"][0]["event_id"], own["event_id"]);

    let seal_path = PathBuf::from(bundle_res["seal_out"].as_str().unwrap());
    let seal_text = std::fs::read_to_string(&seal_path).unwrap();
    let report = verify_seal_envelope(&bundle_text, &seal_text, &DefaultSealVerifier).unwrap();
    assert_eq!(report.alg.as_str(), "ed25519");

    // 3. Pre-existing .seal.json target must fail before writing bundle file!
    let pre_bundle = room.directory.path().join("atomic-bundle.json");
    let pre_seal = PathBuf::from(format!("{}.seal.json", pre_bundle.display()));
    std::fs::write(&pre_seal, "keep-existing-seal").unwrap();
    let pre_bundle_arg = pre_bundle.to_string_lossy().into_owned();
    let (acode, ares) = room.json_with(
        &HttpWire::default(),
        &SYSTEM_CLOCK,
        "a",
        &[
            "export",
            "--out",
            &pre_bundle_arg,
            "--format",
            "bundle",
            "--seal-key",
            &key_arg,
        ],
    );
    assert_eq!(acode, 1);
    assert_eq!(ares["code"], "output_exists");
    assert!(!pre_bundle.exists());
    assert_eq!(
        std::fs::read_to_string(&pre_seal).unwrap(),
        "keep-existing-seal"
    );

    // 4. Bundle export for read-only principal with 0 authored posts refuses cleanly and writes nothing.
    let empty_bundle = room.directory.path().join("empty-bundle.json");
    let empty_arg = empty_bundle.to_string_lossy().into_owned();
    let (ecode, eres) = room.json_with(
        &HttpWire::default(),
        &SYSTEM_CLOCK,
        "r",
        &["export", "--out", &empty_arg, "--format", "bundle"],
    );
    assert_eq!(ecode, 1);
    assert_eq!(eres["code"], "empty_export");
    assert!(!empty_bundle.exists());

    // 5. --seal-key with --format plain is rejected at usage before running.
    let (mut uout, mut uerr) = (Vec::new(), Vec::new());
    let ucode = run(
        &room.run_args(
            "a",
            &[
                "export",
                "--out",
                &empty_arg,
                "--seal-key",
                &key_arg,
                "--json",
            ],
        ),
        &HttpWire::default(),
        &mut uout,
        &mut uerr,
    );
    assert_eq!(ucode, 2);
}
