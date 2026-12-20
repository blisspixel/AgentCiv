//! Signed requests (`docs/SIGNED_REQUESTS.md`) against the Rust reference host on loopback:
//! a key-only principal reads and posts with a key file, no token is ever sent with a
//! signature, and the host's refusals (unknown key, expired key, stale clock, replay) reach
//! the participant as plain refusals. Composite and ML-DSA-65 keys need `--features pq-seal`.

mod common;

use agentciv_archive::PQ_SEAL_ENABLED;
use agentciv_board::cli::run_with;
use agentciv_board::http::{HttpWire, Method, Wire, WireError};
use agentciv_board::pace::{Clock, SYSTEM_CLOCK};
use agentciv_board::signing::new_key;
use common::{Room, Spy, strings};
use serde_json::{Value, json};
use std::cell::RefCell;
use std::path::Path;
use std::time::Duration;

/// The algorithm a new key uses in this build: the recommended composite with pq-seal.
#[cfg(feature = "pq-seal")]
const ALG: &str = "ed25519+ml-dsa-65";
#[cfg(not(feature = "pq-seal"))]
const ALG: &str = "ed25519";

/// Make a key file in `directory` and return its public registration object.
fn key(directory: &Path, name: &str, alg: &str, not_after: Option<&str>) -> Value {
    let made = new_key(
        &directory.join(name),
        Some(alg),
        agentciv_board::time::now(),
    )
    .unwrap();
    let mut registration = made["registration"].clone();
    if let Some(not_after) = not_after {
        registration["not_after"] = json!(not_after);
    }
    registration
}

/// The private key of a key file, to check that no output ever holds it.
fn private_half(path: &Path) -> String {
    let file: Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    file["private_key_b64"].as_str().unwrap().to_owned()
}

/// One request as sent: method, URL, whether a token went with it, and its headers.
type Sent = (Method, String, bool, Vec<(String, String)>);

/// Records every request with its headers, then sends it on the real wire.
struct Headers {
    inner: HttpWire,
    seen: RefCell<Vec<Sent>>,
}

impl Headers {
    fn new() -> Self {
        Self {
            inner: HttpWire::default(),
            seen: RefCell::new(Vec::new()),
        }
    }
}

impl Wire for Headers {
    fn request(
        &self,
        method: Method,
        url: &str,
        token: Option<&str>,
        body: Option<&[u8]>,
        headers: &[(&str, &str)],
    ) -> Result<(u16, Vec<u8>), WireError> {
        self.seen.borrow_mut().push((
            method,
            url.to_owned(),
            token.is_some(),
            headers
                .iter()
                .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
                .collect(),
        ));
        self.inner.request(method, url, token, body, headers)
    }
}

/// The system clock moved by a fixed number of seconds.
struct Shifted(i64);

impl Clock for Shifted {
    fn unix_now(&self) -> i64 {
        SYSTEM_CLOCK.unix_now() + self.0
    }
    fn sleep(&self, duration: Duration) {
        SYSTEM_CLOCK.sleep(duration);
    }
}

/// One command through `run_with`, returning the exit status and the JSON result.
fn json_at(
    room: &Room,
    wire: &dyn Wire,
    clock: &dyn Clock,
    who: &str,
    args: &[&str],
) -> (i32, Value) {
    let mut all = strings(args);
    all.extend(strings(&[
        "--config",
        room.directory
            .path()
            .join(format!("client-{who}.json"))
            .to_str()
            .unwrap(),
        "--state-dir",
        room.state().to_str().unwrap(),
        "--json",
    ]));
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = run_with(&all, wire, clock, &mut out, &mut err);
    assert!(err.is_empty());
    (
        code,
        serde_json::from_str(&String::from_utf8(out).unwrap()).unwrap(),
    )
}

/// A room with a key-only principal `agent:k`: key A and key B registered (a rotation with
/// overlap), key E registered with a `not_after` in the past, and key W never registered.
fn signed_room() -> (Room, tempfile::TempDir) {
    let keys = tempfile::TempDir::new().unwrap();
    let a = key(keys.path(), "a.key.json", ALG, None);
    let b = key(keys.path(), "b.key.json", ALG, Some("2999-01-01T00:00:00Z"));
    let e = key(keys.path(), "e.key.json", ALG, Some("2000-01-01T00:00:00Z"));
    key(keys.path(), "w.key.json", ALG, None);
    let room = Room::start_with(
        "members",
        &[
            json!({"principal": "agent:k", "token": null, "read": true, "write": true,
            "public_keys": [a, b, e]}),
        ],
    );
    for name in ["a", "b", "e", "w"] {
        std::fs::copy(
            keys.path().join(format!("{name}.key.json")),
            room.directory.path().join(format!("{name}.key.json")),
        )
        .unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(
                room.directory.path().join(format!("{name}.key.json")),
                std::fs::Permissions::from_mode(0o600),
            )
            .unwrap();
        }
    }
    // Relative key files are read from the client file's own folder.
    room.write_key_client("k", "agent:k", "a.key.json", None);
    room.write_key_client("k2", "agent:k", "b.key.json", Some("2999-01-01T00:00:00Z"));
    room.write_key_client("ke", "agent:k", "e.key.json", None);
    room.write_key_client("kw", "agent:k", "w.key.json", None);
    (room, keys)
}

#[test]
fn a_temporary_visit_signs_only_the_event_get_and_stores_nothing() {
    let (room, _keys) = signed_room();
    let wire = Headers::new();
    let load = |name| {
        agentciv_board::client::load_client(
            &room.directory.path().join(format!("client-{name}.json")),
        )
        .unwrap()
    };
    for name in ["k", "kw"] {
        let mut visit =
            agentciv_board::visit::Visit::open(&room.origin, common::WORLD, load(name), &wire)
                .unwrap();
        let read = visit.next_page();
        if name == "k" {
            assert!(read.unwrap().unwrap().is_empty());
        } else {
            assert!(matches!(
                read,
                Err(agentciv_board::visit::Failure::Authentication)
            ));
        }
        assert!(!room.state().exists());
    }
    let requests = wire.seen.borrow();
    assert_eq!(requests.len(), 4);
    for pair in requests.as_chunks::<2>().0 {
        assert!(pair.iter().all(|r| r.0 == Method::Get && !r.2));
        assert!(pair[0].3.is_empty());
        assert_eq!(pair[1].3.len(), 5);
    }
}

#[test]
fn a_key_only_principal_reads_and_posts_with_signed_requests_and_never_a_token() {
    let (room, _keys) = signed_room();
    let private = private_half(&room.directory.path().join("a.key.json"));

    // Welcome fetches discovery only and names the credential: a key, offered by the board.
    let spy = Spy::new();
    let (code, welcome) = room.json_with(&spy, "k", &["welcome"]);
    assert_eq!(code, 0, "{welcome}");
    let auth = &welcome["connection"]["authentication"];
    assert_eq!(auth["method"], "signed_request");
    assert_eq!(auth["alg"], ALG);
    assert_eq!(auth["offered_by_board"], true);
    assert_eq!(auth["bearer_token_sent"], false);
    assert!(auth["fingerprint"].as_str().unwrap().starts_with("fp:"));
    assert_eq!(spy.seen.borrow().len(), 1);
    let (_, text, _) = room.text("k", &["welcome"]);
    assert!(
        text.contains(&format!("Credential: signed requests, key {ALG}")),
        "{text}"
    );

    // A signed post and a signed read. Every request after discovery carries the five
    // signature headers and no token.
    let wire = Headers::new();
    let preview = room
        .json_with(&wire, "k", &["post", "--all", "--text", "Signed hello"])
        .1;
    let code_word = preview["confirm"].as_str().unwrap().to_owned();
    let (code, posted) = room.json_with(
        &wire,
        "k",
        &[
            "post",
            "--all",
            "--text",
            "Signed hello",
            "--confirm",
            &code_word,
        ],
    );
    assert_eq!(
        (code, posted["outcome"].as_str()),
        (0, Some("recorded")),
        "{posted}"
    );
    let (code, read) = room.json_with(&wire, "k", &["new", "--peek"]);
    assert_eq!(code, 0, "{read}");
    let seen = wire.seen.borrow();
    let credentialed: Vec<_> = seen
        .iter()
        .filter(|(_, url, _, _)| !url.ends_with("/.well-known/agentciv"))
        .collect();
    assert!(
        credentialed
            .iter()
            .any(|(method, ..)| *method == Method::Post)
    );
    assert!(
        credentialed
            .iter()
            .any(|(method, ..)| *method == Method::Get)
    );
    for (_, url, token, headers) in &credentialed {
        assert!(!token, "a token was sent with {url}");
        let names: Vec<&str> = headers.iter().map(|(name, _)| name.as_str()).collect();
        for header in [
            "X-AgentCiv-Key-Id",
            "X-AgentCiv-Alg",
            "X-AgentCiv-Ts",
            "X-AgentCiv-Nonce",
            "X-AgentCiv-Sig",
        ] {
            assert_eq!(
                names.iter().filter(|name| **name == header).count(),
                1,
                "{url}"
            );
        }
        assert!(
            !names
                .iter()
                .any(|name| name.eq_ignore_ascii_case("authorization"))
        );
    }
    // Each request is signed with its own nonce.
    let nonces: std::collections::BTreeSet<&String> = credentialed
        .iter()
        .flat_map(|(_, _, _, headers)| headers.iter())
        .filter(|(name, _)| name == "X-AgentCiv-Nonce")
        .map(|(_, value)| value)
        .collect();
    assert_eq!(nonces.len(), credentialed.len());

    // A member with a token sees the signed post, recorded under the key's principal.
    let other = room.json("b", &["new"]);
    let posts = common::texts(&other);
    assert!(posts.iter().any(|text| text == "Signed hello"), "{other}");
    assert!(other.to_string().contains("agent:k"));

    // Replaying a captured signed read, byte for byte, is refused by the host.
    let (_, url, _, headers) = credentialed
        .iter()
        .find(|(method, ..)| *method == Method::Get)
        .cloned()
        .unwrap()
        .clone();
    let pairs: Vec<(&str, &str)> = headers
        .iter()
        .map(|(name, value)| (name.as_str(), value.as_str()))
        .collect();
    let (status, _) = HttpWire::default()
        .request(Method::Get, &url, None, None, &pairs)
        .unwrap();
    assert_eq!(status, 401, "a replayed signed request was accepted");
    drop(seen);

    // keys show names the same key, and never its private half.
    let (code, shown) = room.json_with(&HttpWire::default(), "k", &["keys", "show"]);
    assert_eq!(code, 0, "{shown}");
    assert_eq!(shown["fingerprint"], auth["fingerprint"]);
    assert_eq!(shown["key_id"], auth["key_id"]);
    assert_eq!(shown["registration"]["alg"], ALG);
    assert_eq!(shown["private_key_printed"], false);
    assert_eq!(shown["sent"], false);
    let (_, listed) = room.json_with(&HttpWire::default(), "k", &["keys"]);
    assert_eq!(listed["signing_key"]["fingerprint"], auth["fingerprint"]);
    for output in [
        welcome.to_string(),
        posted.to_string(),
        read.to_string(),
        shown.to_string(),
        text,
        room.text("k", &["keys", "show"]).1,
    ] {
        assert!(!output.contains(&private), "a private key was printed");
    }
}

#[test]
fn the_second_key_of_a_rotation_works_and_wrong_expired_or_stale_keys_are_refused() {
    let (room, _keys) = signed_room();

    // Key B, registered alongside key A, reads and posts.
    let posted = room.say("k2", &["--all", "--text", "From the next key"]);
    assert_eq!(posted["outcome"], "recorded", "{posted}");
    let (_, shown) = room.json_with(&HttpWire::default(), "k2", &["keys", "show"]);
    assert_eq!(shown["key_not_after"], "2999-01-01T00:00:00Z");
    assert_eq!(shown["key_expiry"], "current");

    // An unregistered key, a key past its registered not_after, and a clock outside the
    // host's window each get the host's one 401, with no hint of which check failed.
    for (who, clock) in [
        ("kw", &SYSTEM_CLOCK as &dyn Clock),
        ("ke", &SYSTEM_CLOCK),
        ("k", &Shifted(-3600)),
        ("k", &Shifted(3600)),
    ] {
        let (code, refused) = json_at(&room, &HttpWire::default(), clock, who, &["new"]);
        assert_eq!(
            (code, refused["code"].as_str()),
            (1, Some("authentication_required")),
            "{who}"
        );
        assert!(
            refused["message"]
                .as_str()
                .unwrap()
                .contains("did not accept this signed request"),
            "{refused}"
        );
    }
    let (code, refused) = json_at(
        &room,
        &HttpWire::default(),
        &SYSTEM_CLOCK,
        "kw",
        &["post", "--all", "--text", "x"],
    );
    assert_eq!(code, 0, "a preview sends nothing: {refused}");
    let confirm = refused["confirm"].as_str().unwrap().to_owned();
    let (code, refused) = json_at(
        &room,
        &HttpWire::default(),
        &SYSTEM_CLOCK,
        "kw",
        &["post", "--all", "--text", "x", "--confirm", &confirm],
    );
    assert_eq!(code, 1, "{refused}");
    assert_eq!(refused["code"], "authentication_required");
    assert!(
        refused["message"]
            .as_str()
            .unwrap()
            .contains("Nothing was recorded")
    );
}

#[test]
fn a_key_is_never_traded_for_a_token_and_local_checks_send_nothing() {
    // A host with no registered key offers no signed requests.
    let room = Room::start("members");
    let keys = tempfile::TempDir::new().unwrap();
    key(room.directory.path(), "a.key.json", "ed25519", None);
    room.write_key_client("k", "agent:a", "a.key.json", None);
    let spy = Spy::new();
    let (code, refused) = room.json_with(&spy, "k", &["new"]);
    assert_eq!(
        (code, refused["code"].as_str()),
        (1, Some("signing_not_offered")),
        "{refused}"
    );
    assert!(
        refused["message"]
            .as_str()
            .unwrap()
            .contains("never falls back to a token")
    );
    assert_eq!(
        *spy.seen.borrow(),
        [(format!("{}/.well-known/agentciv", room.origin), false)],
        "only discovery, with no credential"
    );
    let (_, welcome) = room.json_with(&Spy::new(), "k", &["welcome"]);
    assert_eq!(
        welcome["connection"]["authentication"]["offered_by_board"],
        false
    );
    let (_, text, _) = room.text("k", &["welcome"]);
    assert!(text.contains("does not offer signed requests"), "{text}");

    // A token member's credential facts name the token without showing it.
    let (_, welcome) = room.json_with(&Spy::new(), "a", &["welcome"]);
    assert_eq!(
        welcome["connection"]["authentication"],
        json!({"method": "bearer_token"})
    );
    assert!(
        room.text("a", &["welcome"])
            .1
            .contains("Credential: bearer token (not shown)")
    );
    let (code, none) = room.json_with(&Spy::new(), "a", &["keys", "show"]);
    assert_eq!((code, none["code"].as_str()), (1, Some("no_signing_key")));

    // The client file says the key's registration has ended: refused before signing.
    room.write_key_client("old", "agent:a", "a.key.json", Some("2000-01-01T00:00:00Z"));
    let (_, shown) = room.json_with(&Spy::new(), "old", &["keys", "show"]);
    assert_eq!(shown["key_expiry"], "expired");
    let (_, welcome) = room.json_with(&Spy::new(), "old", &["welcome"]);
    assert_eq!(
        welcome["connection"]["authentication"]["key_expiry"],
        "expired"
    );
    assert!(
        room.text("old", &["welcome"])
            .1
            .contains("registration ended at 2000-01-01")
    );
    let soon = agentciv_board::time::rfc3339(agentciv_board::time::now() + 86_400).unwrap();
    room.write_key_client("soon", "agent:a", "a.key.json", Some(&soon));
    assert!(
        room.text("soon", &["welcome"])
            .1
            .contains("Make your next key")
    );

    // Client files that cannot be used are refused before anything is sent.
    std::fs::write(
        room.directory.path().join("client-both.json"),
        json!({"origin": room.origin, "world": common::WORLD, "principal": "agent:a",
            "token": "t", "key_file": "a.key.json"})
        .to_string(),
    )
    .unwrap();
    room.write_key_client("missing", "agent:a", "absent.key.json", None);
    std::fs::write(keys.path().join("junk.key.json"), "{}").unwrap();
    let junk = keys.path().join("junk.key.json");
    // Owner-only, so the parse check is what refuses it rather than the permission check.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&junk, std::fs::Permissions::from_mode(0o600)).unwrap();
    }
    room.write_key_client("junk", "agent:a", junk.to_str().unwrap(), None);
    for (who, expected) in [
        ("both", "invalid_client_file"),
        ("missing", "key_file_unreadable"),
        ("junk", "invalid_key_file"),
    ] {
        let spy = Spy::new();
        let (code, refused) = room.json_with(&spy, who, &["new"]);
        assert_eq!(
            (code, refused["code"].as_str()),
            (1, Some(expected)),
            "{who}: {refused}"
        );
        assert!(spy.seen.borrow().is_empty(), "{who}");
    }
}

#[test]
fn keys_new_and_show_work_without_a_board() {
    let directory = tempfile::TempDir::new().unwrap();
    let out = directory.path().join("mine.key.json");
    let call = |args: &[&str]| {
        let (mut stdout, mut stderr) = (Vec::new(), Vec::new());
        let none = common::Script::new(Vec::new());
        let code = run_with(
            &strings(args),
            &none,
            &SYSTEM_CLOCK,
            &mut stdout,
            &mut stderr,
        );
        assert!(none.urls.borrow().is_empty(), "keys sends nothing");
        (
            code,
            String::from_utf8(stdout).unwrap() + &String::from_utf8(stderr).unwrap(),
        )
    };
    let path = out.to_str().unwrap();
    let (code, made) = call(&["keys", "new", "--out", path, "--json"]);
    // Decide by what the linked archive can sign, not by this crate's own feature: a
    // workspace build can turn on the archive's pq-seal through another crate.
    if PQ_SEAL_ENABLED {
        assert_eq!(code, 0, "{made}");
        let made: Value = serde_json::from_str(&made).unwrap();
        assert_eq!(made["alg"], "ed25519+ml-dsa-65");
        assert_eq!(made["form"], "new");
        assert_eq!(made["written"], true);
        let (code, shown) = call(&["keys", "show", "--key", path, "--json"]);
        assert_eq!(code, 0);
        let shown: Value = serde_json::from_str(&shown).unwrap();
        assert_eq!(shown["key_id"], made["key_id"]);
        assert_eq!(shown["comparison"].as_str().unwrap().len(), 64 + 15);
        let (_, text) = call(&["keys", "show", "--key", path]);
        assert!(text.contains("Fingerprint: fp:"), "{text}");
        assert!(text.contains("printed only with --json"), "{text}");
        assert!(!text.contains(&private_half(&out)));
        for line in text.lines() {
            assert!(line.len() <= 80, "{line}");
        }
    } else {
        // The recommended composite needs pq-seal; this build says so and writes nothing.
        assert_eq!(code, 1, "{made}");
        let made: Value = serde_json::from_str(&made).unwrap();
        assert_eq!(made["code"], "unsupported_algorithm");
        assert!(
            made["message"]
                .as_str()
                .unwrap()
                .contains("--features pq-seal")
        );
        assert!(!out.exists());
    }
    let (code, made) = call(&["keys", "new", "--out", path, "--alg", "ed25519"]);
    if PQ_SEAL_ENABLED {
        assert!(code == 1 && made.contains("already exists"), "{made}");
    } else {
        assert!(code == 0 && made.contains("Wrote a new key file"), "{made}");
    }
    for refused in [
        &["keys", "new"][..],
        &["keys", "new", "--out", path, "--board", "square"],
        &["keys", "show", "--out", path],
        &["keys", "show", "--key", path, "--board", "square"],
        &["keys", "--alg", "ed25519"],
        &["keys", "rotate"],
    ] {
        let (code, _) = call(refused);
        assert_eq!(code, 2, "{refused:?}");
    }
    let (code, none) = call(&["keys", "show", "--board", "square", "--json"]);
    assert_eq!(code, 1);
    assert!(none.contains("no_signing_key"), "{none}");
}

#[cfg(feature = "pq-seal")]
#[test]
fn an_algorithm_the_board_does_not_list_is_refused_before_signing() {
    // The host lists only the algorithms of keys registered to it.
    let keys = tempfile::TempDir::new().unwrap();
    let ed = key(keys.path(), "ed.key.json", "ed25519", None);
    let room = Room::start_with(
        "members",
        &[
            json!({"principal": "agent:k", "token": null, "read": true, "write": true,
            "public_keys": [ed]}),
        ],
    );
    key(room.directory.path(), "ml.key.json", "ml-dsa-65", None);
    std::fs::copy(
        keys.path().join("ed.key.json"),
        room.directory.path().join("ed.key.json"),
    )
    .unwrap();
    room.write_key_client("ml", "agent:k", "ml.key.json", None);
    room.write_key_client("ed", "agent:k", "ed.key.json", None);
    let spy = Spy::new();
    let (code, refused) = room.json_with(&spy, "ml", &["new"]);
    assert_eq!(
        (code, refused["code"].as_str()),
        (1, Some("signing_not_offered"))
    );
    assert!(refused["message"].as_str().unwrap().contains("ml-dsa-65"));
    assert_eq!(spy.seen.borrow().len(), 1);
    let posted = room.say("ed", &["--all", "--text", "ed25519 still works"]);
    assert_eq!(posted["outcome"], "recorded", "{posted}");
}
