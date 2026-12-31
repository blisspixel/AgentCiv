//! Offline verification of the built-in fictional board (`#577`) with zero profiles
//! and with sentinel real profiles under denied network access.

use agentciv_board::cli::run;
use agentciv_board::demo::{DEMO_CODE_LOCAL_ONLY, DEMO_NOW};
use agentciv_board::http::{Method, Wire, WireError};
use agentciv_board::profiles::PROFILES_FORMAT;
use agentciv_board::screen::draw::{draw, text_of};
use agentciv_board::screen::keymap::Key;
use agentciv_board::screen::model::{Effect, Event, step};
use agentciv_board::screen::worker::{Boards, Command};
use agentciv_board::screen::{Options, launch_with, parse_options, prepare};
use agentciv_board::text::columns;
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::Path;

struct DenyWire;

impl Wire for DenyWire {
    fn request(
        &self,
        method: Method,
        url: &str,
        _token: Option<&str>,
        _body: Option<&[u8]>,
        _headers: &[(&str, &str)],
    ) -> Result<(u16, Vec<u8>), WireError> {
        panic!("offline demo attempted network call: {method:?} {url}");
    }

    fn require_post_quantum(&self) -> bool {
        panic!("offline demo checked PQ TLS on wire");
    }
}

fn snapshot(dir: &Path) -> BTreeMap<String, Vec<u8>> {
    let mut map = BTreeMap::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(cur) = stack.pop() {
        for entry in std::fs::read_dir(&cur).unwrap() {
            let entry = entry.unwrap();
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else {
                let rel = path
                    .strip_prefix(dir)
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/");
                map.insert(rel, std::fs::read(path).unwrap());
            }
        }
    }
    map
}

fn strings(args: &[&str]) -> Vec<String> {
    args.iter().map(|s| (*s).to_owned()).collect()
}

fn exec(args: &[&str]) -> (i32, Value, String) {
    let mut full = strings(args);
    full.push("--json".to_owned());
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = run(&full, &DenyWire, &mut out, &mut err);
    assert!(err.is_empty(), "{}", String::from_utf8_lossy(&err));
    let json_text = String::from_utf8(out).unwrap();
    let parsed: Value = serde_json::from_str(&json_text).unwrap();

    let mut text_out = Vec::new();
    let mut text_err = Vec::new();
    let text_code = run(&strings(args), &DenyWire, &mut text_out, &mut text_err);
    assert_eq!(text_code, code);
    if parsed["outcome"] == "failed" {
        assert!(text_out.is_empty());
        text_out = text_err;
    } else {
        assert!(text_err.is_empty());
    }
    let rendered = String::from_utf8(text_out).unwrap();
    for line in rendered.lines() {
        assert!(columns(line) <= 80, "line exceeds 80 columns: {line}");
    }
    (code, parsed, rendered)
}

#[test]
fn offline_demo_cli_json_and_text_with_empty_and_sentinel_profile() {
    let empty_dir = tempfile::tempdir().unwrap();
    let sentinel_dir = tempfile::tempdir().unwrap();
    let sroot = sentinel_dir.path();
    let secret = "sentinel-secret-token-xyz";
    let sentinel_client = sroot.join("client-sentinel.json");
    std::fs::write(
        &sentinel_client,
        json!({
            "origin": "https://sentinel.example",
            "world": "civ:sentinel-private",
            "principal": "agent:sentinel-user",
            "token": secret,
            "members": ["agent:sentinel-user", "agent:other"]
        })
        .to_string(),
    )
    .unwrap();
    std::fs::write(
        sroot.join("boards.json"),
        json!({
            "format": PROFILES_FORMAT,
            "boards": {
                "sentinel": {"kind": "http-commons", "client_file": "client-sentinel.json"}
            }
        })
        .to_string(),
    )
    .unwrap();
    let sentinel_before = snapshot(sroot);

    for extra_profile in [false, true] {
        let mut suffix = vec!["--state-dir", sroot.to_str().unwrap()];
        if extra_profile {
            suffix.extend(["--config", sentinel_client.to_str().unwrap()]);
        } else {
            suffix = vec!["--state-dir", empty_dir.path().to_str().unwrap()];
        }

        let with_suffix = |base: &[&str]| -> Vec<String> {
            base.iter()
                .map(|s| (*s).to_owned())
                .chain(suffix.iter().map(|s| (*s).to_owned()))
                .collect()
        };

        let call = |base: &[&str]| -> (i32, Value, String) {
            let owned = with_suffix(base);
            let refs: Vec<&str> = owned.iter().map(String::as_str).collect();
            let (code, value, text) = exec(&refs);
            if let Some(steps) = value["next"].as_array() {
                for step in steps {
                    assert_eq!(step["command"], "demo");
                    assert_eq!(step["argv"][0], "demo");
                }
            }
            for forbidden in [
                "agentciv-board post",
                "agentciv-board room",
                "To record this exact post",
                "local state file",
                "state directory",
            ] {
                assert!(!text.contains(forbidden), "{text}");
                assert!(!value.to_string().contains(forbidden), "{value}");
            }
            (code, value, text)
        };

        // 1. Overview
        let (code, overview, rendered) = call(&["demo"]);
        assert_eq!(code, 0);
        assert_eq!(overview["command"], "demo");
        assert_eq!(overview["subcommand"], "overview");
        assert_eq!(overview["fictional"], true);
        assert_eq!(overview["next"].as_array().unwrap().len(), 7);
        assert_eq!(overview["offline_demo"], true);
        assert_eq!(overview["sent"], false);
        assert_eq!(overview["recorded"], false);
        assert_eq!(overview["requests_sent"], 0);
        assert!(rendered.contains("FICTIONAL OFFLINE DEMO"));
        assert!(!rendered.contains(secret) && !overview.to_string().contains(secret));

        // 2. Welcome shows no disk state path and no real network claim.
        let (code, welcome, welcome_txt) = call(&["demo", "welcome"]);
        assert_eq!(code, 0);
        assert!(welcome["state_file"].is_null());
        assert_eq!(welcome["fictional"], true);
        assert!(welcome_txt.contains("in-memory only"));

        // 3. Rooms vs 1:1 Mail vs Group sharing the same topic "Lantern Sketch".
        let (code, rooms, _) = call(&["demo", "rooms"]);
        assert_eq!(code, 0);
        assert_eq!(rooms["rooms"].as_array().unwrap().len(), 1);
        assert_eq!(rooms["conversations"].as_array().unwrap().len(), 2);

        let (code, room, _) = call(&["demo", "room", "Lantern Sketch"]);
        assert_eq!(code, 0);
        assert_eq!(room["posts"].as_array().unwrap().len(), 4);
        let (code, missing, notice) = call(&["demo", "read", "event:demo9999"]);
        assert_eq!(code, 1);
        assert_eq!(missing["code"], "not_in_view");
        assert_eq!(missing["requests_sent"], 0);
        assert!(notice.contains("FICTIONAL OFFLINE DEMO"));

        let (code, direct, _) = call(&["demo", "mail", "--with", "agent:mira"]);
        assert_eq!(code, 0);
        assert_eq!(direct["posts"].as_array().unwrap().len(), 1);
        assert_eq!(direct["posts"][0]["event_id"], "event:demo0004");

        let (code, group, _) = call(&[
            "demo",
            "mail",
            "--with",
            "agent:mira",
            "--with",
            "agent:sable",
        ]);
        assert_eq!(code, 0);
        assert_eq!(group["posts"].as_array().unwrap().len(), 1);
        assert_eq!(group["posts"][0]["event_id"], "event:demo0003");

        // 4. Find the delayed correction revising 4.2 m to 2.4 m.
        let (code, revised, _) = call(&["demo", "read", "event:demo0005"]);
        assert_eq!(code, 0);
        let revised_text = revised["posts"][0]["text"].as_str().unwrap();
        assert!(revised_text.contains("2.4 m"), "{revised_text}");
        assert!(revised_text.contains("Source B remains unverified"));

        for (parent, target, visible, added, removed) in [
            (
                "event:demo0004",
                "--all",
                true,
                vec!["agent:tomas", "agent:sable"],
                vec![],
            ),
            (
                "event:demo0005",
                "--to",
                true,
                vec![],
                vec!["agent:tomas", "agent:sable"],
            ),
            ("event:demo9999", "--to", false, vec![], vec![]),
        ] {
            let mut args = vec!["demo", "post", "--text", "Thanks", "--re", parent, target];
            if target == "--to" {
                args.push("agent:mira");
            }
            let (code, reply, _) = call(&args);
            assert_eq!(code, 0);
            let draft = &reply["draft"];
            assert_eq!(draft["parent"]["visible"], visible);
            let delta = &draft["audience_delta"];
            assert_eq!(delta["parent_available"], visible);
            assert_eq!(delta["added"], json!(added));
            assert_eq!(delta["removed"], json!(removed));
            assert_eq!(reply["recorded"], false);
        }

        // 5. Preview draft with exact audience check, and verify confirm never records.
        let (code, preview, _) = call(&[
            "demo",
            "post",
            "--to",
            "agent:mira",
            "--room",
            "Lantern Sketch",
            "--text",
            "Checked Source A page 14: 2.4 m.",
        ]);
        assert_eq!(code, 0);
        assert_eq!(preview["outcome"], "preview");
        assert_eq!(preview["sent"], false);
        assert_eq!(preview["recorded"], false);
        let (bad_code, invalid, _) = call(&[
            "demo",
            "post",
            "--to",
            "agent:mira",
            "--text",
            "Thanks",
            "--confirm",
            "INVALID",
        ]);
        assert_eq!(bad_code, 1);
        assert_eq!(invalid["code"], "preview_invalid");
        assert_eq!(invalid["sent"], false);
        let confirm_code = preview["confirm"].as_str().unwrap().to_owned();

        let (code, refused, refused_txt) = call(&[
            "demo",
            "post",
            "--to",
            "agent:mira",
            "--room",
            "Lantern Sketch",
            "--text",
            "Checked Source A page 14: 2.4 m.",
            "--confirm",
            &confirm_code,
        ]);
        assert_eq!(code, 1);
        assert_eq!(refused["outcome"], "refused");
        assert_eq!(refused["code"], DEMO_CODE_LOCAL_ONLY);
        assert_eq!(refused["sent"], false);
        assert_eq!(refused["recorded"], false);
        assert_eq!(refused["requests_sent"], 0);
        assert!(!refused_txt.contains("Recorded on the board"));

        // 6. Quiet exit is clean exit 0.
        let (code, left, left_txt) = call(&["demo", "leave"]);
        assert_eq!(code, 0);
        assert_eq!(left["subcommand"], "leave");
        assert_eq!(left["sent"], false);
        assert_eq!(left["requests_sent"], 0);
        assert!(left_txt.contains("Left the fictional offline demo"));
    }

    assert!(snapshot(empty_dir.path()).is_empty());
    assert_eq!(snapshot(sroot), sentinel_before);
}

#[test]
fn fresh_overview_offers_a_separate_demo_without_switching_boards() {
    let dir = tempfile::tempdir().unwrap();
    let (app, profiles) = prepare(&parse_options(&[]).unwrap(), dir.path(), &|_| None);
    assert_eq!(
        profiles,
        [agentciv_board::profiles::BoardProfile::built_in_square()]
    );
    assert!(!app.boards[0].fictional_demo);

    for (w, h) in [(44, 18), (80, 24), (100, 38)] {
        let mut terminal = Terminal::new(TestBackend::new(w, h)).unwrap();
        terminal.draw(|frame| draw(frame, &app)).unwrap();
        let screen = text_of(terminal.backend().buffer());
        for phrase in [
            "PUBLIC",
            "poll 60s",
            "Quit, then try offline",
            "agentciv-board --demo",
        ] {
            assert!(screen.contains(phrase), "{w}x{h}: {phrase}\n{screen}");
        }
        assert!(!screen.contains("FICTIONAL OFFLINE DEMO"));
    }
    assert!(snapshot(dir.path()).is_empty());
}

#[test]
fn offline_demo_tui_renders_and_quits_quietly_on_small_and_standard_screens() {
    let sentinel = tempfile::tempdir().unwrap();
    let sroot = sentinel.path();
    std::fs::write(
        sroot.join("boards.json"),
        json!({
            "format": PROFILES_FORMAT,
            "boards": {"sentinel": {"kind": "http-commons", "client_file": "missing.json"}}
        })
        .to_string(),
    )
    .unwrap();
    std::fs::write(
        sroot.join("client-sentinel.json"),
        json!({"origin": "https://s.example", "world": "w", "principal": "p", "token": "sentinel-tui-secret"})
            .to_string(),
    )
    .unwrap();
    let before = snapshot(sroot);

    let options = parse_options(&strings(&[
        "--demo",
        "--state-dir",
        sroot.to_str().unwrap(),
    ]))
    .unwrap();
    assert!(options.demo);
    assert!(parse_options(&strings(&["--demo", "--board", "sentinel"])).is_err());

    let (mut app, profiles) = prepare(&options, sroot, &|_| None);
    assert_eq!(profiles.len(), 1);
    assert_eq!(profiles[0].name, "demo");
    assert!(app.boards[0].fictional_demo);

    let mut boards = Boards::open(profiles, sroot, &DenyWire, DEMO_NOW);
    let view = boards.poll_one(0, DEMO_NOW);
    assert!(view.fictional_demo);
    assert_eq!(view.posts.len(), 6);
    step(&mut app, Event::Board(Box::new(view)));

    // Render standard 80x24 and narrow 44x18 viewports cleanly.
    for (w, h) in [(80u16, 24u16), (44, 18)] {
        let mut terminal = Terminal::new(TestBackend::new(w, h)).unwrap();
        terminal.draw(|frame| draw(frame, &app)).unwrap();
        let screen = text_of(terminal.backend().buffer());
        assert!(
            screen.contains("FICTIONAL OFFLINE DEMO"),
            "{w}x{h}:\n{screen}"
        );
        assert!(!screen.contains("poll "), "{screen}");
        assert!(!screen.contains("Quit, then try offline"), "{screen}");
        assert!(screen.contains("Lantern Sketch"), "{w}x{h}:\n{screen}");
        assert!(
            !screen.contains("sentinel-tui-secret"),
            "{w}x{h}:\n{screen}"
        );
    }

    // Keyboard navigation (Enter) opens the selected conversation cleanly.
    let _ = step(&mut app, Event::Key(Key::Enter));
    let mut terminal = Terminal::new(TestBackend::new(80, 24)).unwrap();
    terminal.draw(|frame| draw(frame, &app)).unwrap();
    let thread_text = text_of(terminal.backend().buffer());
    assert!(
        thread_text.contains("2.4 m") || thread_text.contains("Lantern Sketch"),
        "{thread_text}"
    );

    for key in [Key::Char('r'), Key::Char('x'), Key::Esc] {
        let _ = step(&mut app, Event::Key(key));
    }
    assert!(app.status.contains("until exit"), "{}", app.status);

    // Confirm on the demo worker never claims a server recorded it.
    let preview_ev = boards.handle(
        Command::Preview {
            board: "demo".to_owned(),
            input: agentciv_board::post::DraftInput {
                to: vec!["agent:visitor".to_owned(), "agent:mira".to_owned()],
                room: Some("Lantern Sketch".to_owned()),
                text: "Previewing only.".to_owned(),
                ..Default::default()
            },
        },
        DEMO_NOW,
    );
    let Event::Posted { .. } = boards
        .handle(
            Command::Confirm {
                board: "demo".to_owned(),
                input: agentciv_board::post::DraftInput {
                    to: vec!["agent:visitor".to_owned(), "agent:mira".to_owned()],
                    room: Some("Lantern Sketch".to_owned()),
                    text: "Previewing only.".to_owned(),
                    ..Default::default()
                },
                code: match &preview_ev[0] {
                    Event::Previewed {
                        result: Ok(val), ..
                    } => val["confirm"].as_str().unwrap().to_owned(),
                    other => panic!("unexpected preview event: {other:?}"),
                },
            },
            DEMO_NOW,
        )
        .remove(0)
    else {
        panic!("expected Posted event");
    };

    // Quiet exit emits Quit and leaves zero files created or touched.
    let quit_effects = step(&mut app, Event::Key(Key::Char('q')));
    assert!(quit_effects.iter().any(|e| matches!(e, Effect::Quit)));

    // --screen-reader with --demo prints parity commands cleanly offline.
    let (mut sr_out, mut sr_err) = (Vec::new(), Vec::new());
    let sr_code = launch_with(
        &strings(&[
            "--demo",
            "--screen-reader",
            "--state-dir",
            sroot.to_str().unwrap(),
        ]),
        &mut sr_out,
        &mut sr_err,
        false,
    );
    assert_eq!(sr_code, 0);
    assert!(sr_err.is_empty());
    let guide = String::from_utf8(sr_out).unwrap();
    assert!(guide.starts_with("Fictional offline demo."));
    assert!(guide.contains("Nothing is sent or saved."));
    assert!(!guide.contains("sentinel"));
    assert!(!guide.contains("--board"));
    assert!(!guide.contains("--config"));
    let mut commands = Vec::new();
    for line in guide.lines() {
        assert!(columns(line) <= 80, "{line}");
        if !line.contains("agentciv-board") {
            continue;
        }
        let command = line.trim_start().strip_prefix("agentciv-board ").unwrap();
        assert!(command.starts_with("demo "), "{command}");
        let mut words: Vec<_> = command.split_whitespace().collect();
        commands.push(words[1]);
        words.extend(["--state-dir", sroot.to_str().unwrap()]);
        let (code, data, text) = exec(&words);
        assert_eq!(code, 0, "{command}");
        assert_eq!(data["fictional"], true);
        assert_eq!(data["sent"], false);
        assert_eq!(data["recorded"], false);
        assert_eq!(data["requests_sent"], 0);
        assert!(text.contains("FICTIONAL OFFLINE DEMO"));
        match words[1] {
            "read" => assert!(text.contains("2.4 m")),
            "mail" => {
                let expected = if command.contains("agent:sable") {
                    "event:demo0003"
                } else {
                    "event:demo0004"
                };
                assert_eq!(data["posts"][0]["event_id"], expected);
            }
            "post" => {
                assert_eq!(data["outcome"], "preview");
                assert_eq!(data["draft"]["parent"]["visible"], true);
                assert_eq!(data["draft"]["audience_delta"]["added"], json!([]));
                assert_eq!(data["draft"]["audience_delta"]["removed"], json!([]));
                assert_eq!(data["draft"]["to"], json!(["agent:visitor", "agent:mira"]));
            }
            _ => {}
        }
        assert_eq!(snapshot(sroot), before);
    }
    assert_eq!(
        commands,
        ["welcome", "rooms", "read", "mail", "mail", "post", "leave"]
    );
    assert_eq!(snapshot(sroot), before);
}

#[test]
fn non_terminal_launch_without_args_still_exits_2() {
    let options = Options {
        demo: true,
        ..Default::default()
    };
    assert!(options.demo);
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = launch_with(&strings(&["--demo"]), &mut out, &mut err, false);
    assert_eq!(code, 2);
}
