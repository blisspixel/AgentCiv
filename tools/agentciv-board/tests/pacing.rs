//! Pacing through the line face, with an injected clock so nothing really sleeps: waits
//! the board asks for, bounded backoff, a hold that a later run honours without sending,
//! and a post sent again only with its fixed id and exact bytes.

mod common;

use agentciv_board::cli::run_with;
use agentciv_board::http::{HttpWire, Method, Wire, WireError};
use agentciv_board::pace::Clock;
use common::{Scripted, discovery, event, page};
use serde_json::{Value, json};
use std::cell::{Cell, RefCell};
use std::time::Duration;

const START: i64 = 1_800_000_000;

/// One request as the wire saw it: method, url and body.
type Request = (Method, String, Option<Vec<u8>>);

/// A clock that moves only when slept on, or when a test moves it.
struct Fake {
    now: Cell<i64>,
    slept: RefCell<Vec<Duration>>,
}

impl Fake {
    fn new() -> Self {
        Self {
            now: Cell::new(START),
            slept: RefCell::new(Vec::new()),
        }
    }
}

impl Clock for Fake {
    fn unix_now(&self) -> i64 {
        self.now.get()
    }
    fn sleep(&self, duration: Duration) {
        self.slept.borrow_mut().push(duration);
        self.now
            .set(self.now.get() + i64::try_from(duration.as_secs()).unwrap());
    }
}

/// Canned answers with an optional `Retry-After`, recording each request's method, url
/// and body.
struct Hinted {
    answers: RefCell<Vec<(u16, String, Option<u64>)>>,
    hint: Cell<Option<u64>>,
    seen: RefCell<Vec<Request>>,
}

impl Hinted {
    fn new(mut answers: Vec<(u16, String, Option<u64>)>) -> Self {
        answers.reverse();
        Self {
            answers: RefCell::new(answers),
            hint: Cell::new(None),
            seen: RefCell::new(Vec::new()),
        }
    }
}

impl Wire for Hinted {
    fn request(
        &self,
        method: Method,
        url: &str,
        _token: Option<&str>,
        body: Option<&[u8]>,
        _headers: &[(&str, &str)],
    ) -> Result<(u16, Vec<u8>), WireError> {
        self.seen
            .borrow_mut()
            .push((method, url.to_owned(), body.map(<[u8]>::to_vec)));
        let (status, body, hint) = self
            .answers
            .borrow_mut()
            .pop()
            .expect("an unscripted request was made");
        self.hint.set(hint);
        Ok((status, body.into_bytes()))
    }
    fn retry_after(&self) -> Option<u64> {
        self.hint.get()
    }
}

fn ok(body: String) -> (u16, String, Option<u64>) {
    (200, body, None)
}

fn wait(status: u16, seconds: Option<u64>) -> (u16, String, Option<u64>) {
    (status, String::new(), seconds)
}

/// Run one command; every answer must be used. Returns (status, result, requests).
fn call(
    s: &Scripted,
    clock: &Fake,
    answers: Vec<(u16, String, Option<u64>)>,
    args: &[&str],
) -> (i32, Value, Vec<Request>) {
    let wire = Hinted::new(answers);
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = run_with(&s.arguments(args, true), &wire, clock, &mut out, &mut err);
    assert!(wire.answers.borrow().is_empty(), "answers were left unused");
    (
        code,
        serde_json::from_str(&String::from_utf8(out).unwrap()).unwrap(),
        wire.seen.into_inner(),
    )
}

fn state(s: &Scripted) -> Value {
    let file = std::fs::read_dir(s.directory.path().join("state"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .find(|path| path.extension().is_some_and(|ext| ext == "json"))
        .unwrap();
    serde_json::from_str(&std::fs::read_to_string(file).unwrap()).unwrap()
}

fn one_post() -> String {
    page(json!([event(1, "agent:you", "hello")]), "c1", false)
}

#[test]
fn cursor_capacity_stops_one_read_without_blocking_other_reads() {
    let s = Scripted::new();
    let clock = Fake::new();
    let problem = json!({"code":"cursor_capacity","detail":"untrusted-words"}).to_string();
    let (code, error, requests) = call(
        &s,
        &clock,
        vec![ok(discovery()), (429, problem.clone(), None)],
        &["rooms"],
    );
    assert_eq!(code, 1, "{error}");
    assert_eq!(error["code"], "cursor_capacity");
    assert!(error["retry_after_seconds"].is_null());
    assert!(!error.to_string().contains("untrusted-words"));
    assert_eq!(requests.len(), 2);
    assert!(clock.slept.borrow().is_empty());
    // The next read goes straight through. An explicit wait still applies.
    let (code, read, requests) = call(
        &s,
        &clock,
        vec![ok(discovery()), (429, problem, Some(2)), ok(one_post())],
        &["new", "--peek"],
    );
    assert_eq!(code, 0, "{read}");
    assert_eq!(requests.len(), 3);
    assert_eq!(read["unread"], 1);
    assert_eq!(*clock.slept.borrow(), [Duration::from_secs(2)]);
}

#[test]
fn only_an_unambiguous_authenticated_read_can_signal_capacity() {
    let s = Scripted::new();
    let clock = Fake::new();
    let (code, _, requests) = call(
        &s,
        &clock,
        vec![
            (429, r#"{"code":"cursor_capacity"}"#.into(), None),
            ok(discovery()),
            (
                429,
                r#"{"code":"other","code":"cursor_capacity"}"#.into(),
                None,
            ),
            ok(one_post()),
        ],
        &["rooms"],
    );
    assert_eq!(code, 0);
    assert_eq!(requests.len(), 4);
    assert_eq!(*clock.slept.borrow(), [Duration::from_secs(1); 2]);
}

#[test]
fn a_read_waits_as_asked_then_stops_and_a_later_run_honours_the_hold() {
    let s = Scripted::new();
    let clock = Fake::new();
    // The board names a short wait: the client sits it out once and reads on.
    let (code, read, _) = call(
        &s,
        &clock,
        vec![ok(discovery()), wait(429, Some(2)), ok(one_post())],
        &["new", "--peek"],
    );
    assert_eq!(code, 0, "{read}");
    assert_eq!(read["unread"], 1);
    assert_eq!(read["pacing"]["waited_ms"], 2000);
    assert_eq!(read["pacing"]["waits_ms"], json!([2000]));
    assert_eq!(*clock.slept.borrow(), [Duration::from_secs(2)]);

    // No stated wait: 1, 2 then 4 seconds, then it stops with a hold of 8 seconds.
    clock.slept.borrow_mut().clear();
    let (code, limited, requests) = call(
        &s,
        &clock,
        vec![
            ok(discovery()),
            wait(429, None),
            wait(429, None),
            wait(429, None),
            wait(429, None),
        ],
        &["new", "--peek"],
    );
    assert_eq!(
        (
            code,
            limited["code"].as_str(),
            limited["retry_after_seconds"].as_u64()
        ),
        (4, Some("rate_limited"), Some(8)),
        "{limited}"
    );
    assert_eq!(requests.len(), 5);
    assert_eq!(*clock.slept.borrow(), [1, 2, 4].map(Duration::from_secs));
    assert_eq!(
        state(&s)["pacing"]["read"]["not_before"],
        clock.now.get() + 8
    );

    // A long stated wait is not sat out at all.
    clock.now.set(clock.now.get() + 9);
    let (code, long, _) = call(
        &s,
        &clock,
        vec![ok(discovery()), wait(503, Some(3600))],
        &["rooms"],
    );
    assert_eq!(
        (code, long["retry_after_seconds"].as_u64()),
        (4, Some(3600))
    );
    let hold = &state(&s)["pacing"]["read"];
    assert_eq!(
        (
            hold["status"].as_u64(),
            hold["retry_after_seconds"].as_u64()
        ),
        (Some(503), Some(3600))
    );

    // While it lasts, nothing that contacts the board sends a request.
    for args in [
        &["new"][..],
        &["welcome"],
        &["digest"],
        &["read", "event:1"],
    ] {
        let (code, refused, requests) = call(&s, &clock, vec![], args);
        assert_eq!(
            (code, refused["code"].as_str(), requests.len()),
            (4, Some("board_asked_to_wait"), 0),
            "{args:?}"
        );
        assert_eq!(refused["retry_after_seconds"], 3600);
    }
    // Local commands still work.
    for args in [
        &["keys"][..],
        &["leave"],
        &["post", "--discard"],
        &["commands"],
    ] {
        let (code, _, requests) = call(&s, &clock, vec![], args);
        assert_eq!((code, requests.len()), (0, 0), "{args:?}");
    }
    // The text face says how long.
    let wire = Hinted::new(vec![]);
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = run_with(
        &s.arguments(&["new"], false),
        &wire,
        &clock,
        &mut out,
        &mut err,
    );
    let err = String::from_utf8(err).unwrap();
    assert_eq!(code, 4);
    assert!(err.contains("(retry after: 3600 seconds)"), "{err}");

    // Once it is over, reading goes on and the hold leaves the state file.
    clock.now.set(clock.now.get() + 3600);
    let (code, read, _) = call(
        &s,
        &clock,
        vec![ok(discovery()), ok(page(json!([]), "c1", false))],
        &["new"],
    );
    assert_eq!(code, 0, "{read}");
    assert!(read["pacing"].is_null());
    assert!(state(&s).get("pacing").is_none(), "{}", state(&s));
}

#[test]
fn a_post_is_sent_again_only_with_its_fixed_id_and_bytes_and_a_write_hold_blocks_only_sending() {
    let s = Scripted::new();
    let clock = Fake::new();
    let draft = ["post", "--to", "agent:you", "--text", "hello"];
    let (_, preview, _) = call(&s, &clock, vec![ok(discovery())], &draft);
    let mut confirmed: Vec<&str> = draft.to_vec();
    let code = preview["confirm"].as_str().unwrap().to_owned();
    confirmed.extend(["--confirm", &code]);
    let (status, uncertain, requests) = call(
        &s,
        &clock,
        vec![
            ok(discovery()),
            wait(429, Some(1)),
            wait(429, Some(1)),
            wait(429, Some(1)),
            wait(429, Some(1)),
        ],
        &confirmed,
    );
    assert_eq!(
        (
            status,
            uncertain["outcome"].as_str(),
            uncertain["code"].as_str()
        ),
        (3, Some("uncertain"), Some("http_429")),
        "{uncertain}"
    );
    assert!(uncertain["retry_after_seconds"].as_i64().unwrap() > 0);
    assert!(
        uncertain["message"]
            .as_str()
            .unwrap()
            .contains("asked this client to wait (HTTP 429)")
    );
    assert_eq!(uncertain["pacing"]["waits_ms"], json!([1000, 1000, 1000]));
    let posts: Vec<&Vec<u8>> = requests
        .iter()
        .filter(|(method, _, _)| *method == Method::Post)
        .map(|(_, _, body)| body.as_ref().unwrap())
        .collect();
    assert_eq!(posts.len(), 4);
    assert!(
        posts.iter().all(|body| *body == posts[0]),
        "the bytes changed"
    );
    let sent: Value = serde_json::from_slice(posts[0]).unwrap();
    assert_eq!(sent["id"], preview["message_id"]);
    assert!(state(&s)["pacing"]["write"]["not_before"].is_i64());

    // A write hold stops only sending; reading and previewing go on.
    let (code, refused, requests) = call(&s, &clock, vec![], &["post", "--retry"]);
    assert_eq!(
        (code, refused["code"].as_str(), requests.len()),
        (4, Some("board_asked_to_wait"), 0)
    );
    assert!(
        refused["message"]
            .as_str()
            .unwrap()
            .contains("sending a post")
    );
    let (code, _, _) = call(
        &s,
        &clock,
        vec![ok(discovery()), ok(page(json!([]), "c1", false))],
        &["new"],
    );
    assert_eq!(code, 0);

    // Later, the retry sends the same id and bytes once more, and it is recorded.
    clock.now.set(clock.now.get() + 60);
    let receipt = json!({"type": "receipt", "record_id": preview["message_id"],
        "world": "civ:script", "status": "recorded", "event_id": "event:9", "sequence": 9});
    let (code, recorded, requests) = call(
        &s,
        &clock,
        vec![ok(discovery()), ok(receipt.to_string())],
        &["post", "--retry"],
    );
    assert_eq!(
        (code, recorded["outcome"].as_str()),
        (0, Some("recorded")),
        "{recorded}"
    );
    assert_eq!(requests[1].2.as_ref(), Some(posts[0]));
    assert!(state(&s).get("pacing").is_none());
}

#[test]
fn a_server_error_without_a_stated_wait_is_not_a_request_to_wait() {
    let s = Scripted::new();
    let clock = Fake::new();
    let (code, failed, requests) =
        call(&s, &clock, vec![ok(discovery()), wait(503, None)], &["new"]);
    assert_eq!((code, failed["code"].as_str()), (1, Some("read_failed")));
    assert_eq!(requests.len(), 2);
    assert!(clock.slept.borrow().is_empty());
    // Nothing was kept: no hold, and no state file was even needed.
    assert!(!s.directory.path().join("state").exists());
}

#[test]
fn the_real_wire_reads_retry_after_in_seconds_only() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let origin = format!("http://{}", listener.local_addr().unwrap());
    let server = std::thread::spawn(move || {
        use std::io::{BufRead, BufReader, Write};
        for header in [
            "Retry-After: 7\r\n",
            "Retry-After: Wed, 21 Oct 2026 07:28:00 GMT\r\n",
            "",
        ] {
            let (stream, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            loop {
                let mut line = String::new();
                if reader.read_line(&mut line).unwrap() == 0 || line == "\r\n" {
                    break;
                }
            }
            let mut stream = stream;
            write!(
                stream,
                "HTTP/1.1 429 Too Many Requests\r\n{header}Content-Length: 0\r\nConnection: close\r\n\r\n"
            )
            .unwrap();
        }
    });
    let wire = HttpWire::default();
    for expected in [Some(7), None, None] {
        let (status, _) = wire
            .request(Method::Get, &format!("{origin}/x"), None, None, &[])
            .unwrap();
        assert_eq!((status, wire.retry_after()), (429, expected));
    }
    server.join().unwrap();
}

impl Hinted {
    /// Replace the answers still to come.
    fn then(&self, mut answers: Vec<(u16, String, Option<u64>)>) {
        assert!(self.answers.borrow().is_empty(), "answers were left unused");
        answers.reverse();
        *self.answers.borrow_mut() = answers;
        self.seen.borrow_mut().clear();
    }

    fn sent(&self) -> usize {
        self.seen.borrow().len()
    }
}

/// The screen's board thread honours the same holds as the line face: a read hold stops
/// every read and every posting step that contacts the board, a write hold stops only
/// confirm and retry, every wait the board asks for is kept, and a refresh by hand is
/// throttled per board.
#[test]
fn the_screen_board_thread_honours_holds_and_throttles_refresh() {
    use agentciv_board::profiles::{BoardProfile, Target};
    use agentciv_board::screen::model::Event;
    use agentciv_board::screen::worker::{Boards, Command};

    let s = Scripted::new();
    let home = BoardProfile {
        name: "home".to_owned(),
        kind: "http-commons".to_owned(),
        target: Target::ClientFile(s.client.clone()),
    };
    let state_directory = s.directory.path().join("state");
    let now = agentciv_board::time::now();
    let wire = Hinted::new(vec![]);
    let mut boards = Boards::open(vec![home], &state_directory, &wire, now);
    let input = agentciv_board::post::DraftInput {
        text: "hello".to_owned(),
        to: vec!["agent:you".to_owned()],
        ..Default::default()
    };
    let error_of = |events: &[Event]| match &events[0] {
        Event::Previewed {
            result: Err((code, message)),
            ..
        }
        | Event::Posted {
            result: Err((code, message)),
            ..
        } => (code.clone(), message.clone()),
        other => panic!("expected a refusal, got {other:?}"),
    };

    // A preview reads; a confirm that the board asks to wait leaves a write hold.
    wire.then(vec![ok(discovery())]);
    let previewed = boards.handle(
        Command::Preview {
            board: "home".to_owned(),
            input: input.clone(),
        },
        now,
    );
    let Event::Previewed {
        result: Ok(preview),
        ..
    } = &previewed[0]
    else {
        panic!("{previewed:?}")
    };
    let code = preview["confirm"].as_str().unwrap().to_owned();
    // The session already holds discovery from the preview, so only the post is sent.
    wire.then(vec![wait(429, Some(600))]);
    let confirmed = boards.handle(
        Command::Confirm {
            board: "home".to_owned(),
            input: input.clone(),
            code: code.clone(),
        },
        now,
    );
    let Event::Posted {
        result: Ok(uncertain),
        ..
    } = &confirmed[0]
    else {
        panic!("{confirmed:?}")
    };
    assert_eq!(uncertain["outcome"], "uncertain", "{uncertain}");
    assert_eq!(uncertain["code"], "http_429", "{uncertain}");
    assert!(
        state(&s)["pacing"]["write"]["not_before"]
            .as_i64()
            .is_some_and(|at| at > now),
        "{}",
        state(&s)
    );

    // While the write hold lasts, retry and confirm send nothing; preview still reads.
    wire.then(vec![]);
    let retried = boards.handle(
        Command::Retry {
            board: "home".to_owned(),
        },
        now,
    );
    let (refusal, message) = error_of(&retried);
    assert_eq!(refusal, "board_asked_to_wait");
    assert!(message.contains("sending a post"), "{message}");
    let again = boards.handle(
        Command::Confirm {
            board: "home".to_owned(),
            input: input.clone(),
            code,
        },
        now,
    );
    assert_eq!(error_of(&again).0, "board_asked_to_wait");
    assert_eq!(wire.sent(), 0);
    // A preview is not a send, so the write hold does not stop it.
    let previewed = boards.handle(
        Command::Preview {
            board: "home".to_owned(),
            input: input.clone(),
        },
        now,
    );
    assert!(matches!(
        &previewed[0],
        Event::Previewed { result: Ok(_), .. }
    ));
    // Discarding is local and always allowed.
    wire.then(vec![]);
    let discarded = boards.handle(
        Command::Discard {
            board: "home".to_owned(),
        },
        now,
    );
    assert!(matches!(&discarded[0], Event::Posted { result: Ok(_), .. }));

    // A read the board asks to wait leaves a read hold, shown on the board.
    wire.then(vec![ok(discovery()), wait(429, Some(3600))]);
    let views = boards.poll(now);
    assert_eq!(views[0].error.as_ref().unwrap().0, "rate_limited");
    assert!(state(&s)["pacing"]["read"]["not_before"].as_i64().unwrap() > now);

    // While it lasts, a read sends nothing and says why, keeping what this client holds.
    wire.then(vec![]);
    let views = boards.poll(now);
    let (code, message) = views[0].error.clone().unwrap();
    assert_eq!(code, "board_asked_to_wait");
    assert!(message.contains("contacting it"), "{message}");
    assert_eq!(wire.sent(), 0);
    // And so does a preview.
    let held = boards.handle(
        Command::Preview {
            board: "home".to_owned(),
            input,
        },
        now,
    );
    assert_eq!(error_of(&held).0, "board_asked_to_wait");
    assert_eq!(wire.sent(), 0);

    // A refresh by hand reads a board once, then not again within the gap.
    let first = boards.handle(Command::Poll, now);
    assert_eq!(first.len(), 1);
    let second = boards.handle(Command::Poll, now);
    assert!(second.is_empty(), "a second refresh at once is skipped");
    assert_eq!(wire.sent(), 0);
}

#[test]
fn known_event_keeps_a_new_read_hold_without_replacing_local_history() {
    let s = Scripted::new();
    let clock = Fake::new();
    let (_, page, _) = call(
        &s,
        &clock,
        vec![ok(discovery()), ok(one_post())],
        &["new", "--peek"],
    );
    assert_eq!(page["unread"], 1);
    let mut before = state(&s);
    let doc = common::window_discovery();
    let args = ["history", "event", "event:1"];
    let (code, limited, calls) = call(
        &s,
        &clock,
        vec![ok(doc.to_string()), wait(429, Some(37))],
        &args,
    );
    assert_eq!((code, calls.len()), (4, 2));
    assert_eq!(limited["retry_after_seconds"], 37);
    assert!(clock.slept.borrow().is_empty());
    let mut after = state(&s);
    assert_eq!(after["pacing"]["read"]["not_before"], START + 37);
    for value in [&mut before, &mut after] {
        value.as_object_mut().unwrap().remove("pacing");
    }
    assert_eq!(before, after);
    for command in [&args[..], &["rooms"][..]] {
        let (status, held, calls) = call(&s, &clock, vec![], command);
        assert_eq!(status, 4);
        assert_eq!(held["code"], "board_asked_to_wait");
        assert!(calls.is_empty());
    }
}
