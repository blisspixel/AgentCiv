//! The command table: every command in it is run by the line face on both kinds of board,
//! `commands --json` lists exactly the table, and the exit code table in
//! `docs/BOARD_CLIENT.md` matches the code.

mod common;

use agentciv_board::cli::{run, usage_text};
use agentciv_board::commands::{COMMANDS, EXIT_CODES, GLOBAL_FLAGS, validate_next_argv};
use agentciv_board::http::{HttpWire, Method, Wire, WireError};
use common::{LostAnswers, Room, Script, Scripted, discovery, page, strings};
use serde_json::{Value, json};
use std::cell::RefCell;

const DOC: &str = include_str!("../../../docs/BOARD_CLIENT.md");

/// Answers any read of an HTTP Commons board or a Town Square board with an empty board.
/// It records each request and never accepts a post.
struct Empty {
    seen: RefCell<Vec<(Method, String)>>,
}

impl Wire for Empty {
    fn request(
        &self,
        method: Method,
        url: &str,
        _token: Option<&str>,
        _body: Option<&[u8]>,
        _headers: &[(&str, &str)],
    ) -> Result<(u16, Vec<u8>), WireError> {
        self.seen.borrow_mut().push((method, url.to_owned()));
        assert_eq!(method, Method::Get, "a dispatch check never posts");
        let boundary = json!({"contract": "ephemeral-bbs/0.1-draft", "epoch": "0".repeat(32),
            "epoch_started_at": 1, "oldest_retained_change_seq": 1, "high_water_change_seq": 0});
        let answer = if url.ends_with("/.well-known/agentciv") {
            discovery()
        } else if url.contains("/events") {
            page(json!([]), "c1", false)
        } else if url.ends_with("/v1/info") {
            json!({"contract": "ephemeral-bbs/0.1-draft", "canonical_origin": "https://agentciv.io",
                "writes_enabled": false, "retention_seconds": 86400})
            .to_string()
        } else if url.ends_with("/v1/policy") {
            json!({"contract": "ephemeral-bbs/0.1-draft"}).to_string()
        } else if url.contains("/v1/posts") {
            let mut page = boundary;
            page["posts"] = json!([]);
            page["has_more"] = json!(false);
            page["next_after_seq"] = json!(0);
            page.to_string()
        } else if url.contains("/v1/changes") {
            let mut page = boundary;
            page["changes"] = json!([]);
            page["has_more"] = json!(false);
            page["next_after_change_seq"] = json!(0);
            page.to_string()
        } else {
            panic!("unexpected request {url}");
        };
        Ok((200, answer.into_bytes()))
    }
}

/// The arguments that make one call of each command, with nothing to send.
fn call_of(name: &str, dir: &std::path::Path) -> Vec<String> {
    let args = match name {
        "search" => vec!["search", "garden"],
        "file" => vec!["file", "info", "event:0123456789abcdef0123456789abcdef"],
        "read" => vec!["read", "event:1"],
        "post" => vec!["post", "--text", "hello", "--to", "agent:you"],
        "export" => {
            return vec![
                "export".to_owned(),
                "--out".to_owned(),
                dir.join("export-check.json").to_string_lossy().into_owned(),
                "--format".to_owned(),
                "bundle".to_owned(),
            ];
        }
        other => vec![other],
    };
    args.into_iter().map(str::to_owned).collect()
}

fn result(arguments: &[String], wire: &dyn Wire) -> (i32, Value) {
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = run(arguments, wire, &mut out, &mut err);
    (
        code,
        serde_json::from_str(&String::from_utf8(out).unwrap()).unwrap(),
    )
}

#[test]
fn every_command_in_the_table_is_run_by_the_line_face_on_both_kinds_of_board() {
    let s = Scripted::new();
    for command in COMMANDS {
        let call = call_of(command.name, s.directory.path());
        let call_refs: Vec<&str> = call.iter().map(String::as_str).collect();
        let wire = Empty {
            seen: RefCell::new(Vec::new()),
        };
        let (code, private) = result(&s.arguments(&call_refs, true), &wire);
        assert_ne!(private["code"], "not_dispatched", "{}", command.name);
        assert_ne!(private["code"], "usage", "{}: {private}", command.name);
        assert_eq!(private["command"], command.name);
        assert!(
            command.exit_codes.contains(&code),
            "{}: {code}",
            command.name
        );
        assert_eq!(
            !wire.seen.borrow().is_empty(),
            // Listing drafts is local. Only the resume form checks discovery.
            command.network && command.name != "drafts",
            "{}",
            command.name
        );

        let mut square = call;
        if command.name == "post" {
            // Town Square has no addressed posts; an unaddressed one is refused locally.
            square.truncate(3);
        }
        square.extend(strings(&[
            "--board",
            "square",
            "--json",
            "--state-dir",
            s.directory.path().join("square").to_str().unwrap(),
        ]));
        let wire = Empty {
            seen: RefCell::new(Vec::new()),
        };
        let (code, public) = result(&square, &wire);
        assert_ne!(public["code"], "not_dispatched", "{}", command.name);
        assert!(
            command.exit_codes.contains(&code),
            "{}: {code}",
            command.name
        );
        let refused = ["not_supported_here", "posting_unavailable"]
            .contains(&public["code"].as_str().unwrap_or_default());
        assert_eq!(!refused, command.town_square, "{}: {public}", command.name);
        for (_, url) in wire.seen.borrow().iter() {
            assert!(url.starts_with("https://agentciv.io/v1/"), "{url}");
        }
    }
}

#[test]
fn commands_json_lists_the_table_and_needs_no_board() {
    let none = Script::new(Vec::new());
    let (code, listed) = result(&strings(&["commands", "--json"]), &none);
    assert_eq!(code, 0);
    assert!(none.urls.borrow().is_empty());
    assert_eq!(listed["format"], "agentciv-board-commands/0.1-draft");
    assert_eq!(listed["sent"], false);
    let names: Vec<&str> = listed["commands"]
        .as_array()
        .unwrap()
        .iter()
        .map(|command| command["name"].as_str().unwrap())
        .collect();
    let table: Vec<&str> = COMMANDS.iter().map(|command| command.name).collect();
    assert_eq!(names, table);
    for (described, command) in listed["commands"].as_array().unwrap().iter().zip(COMMANDS) {
        assert_eq!(described["writes"], command.writes.word());
        assert_eq!(described["network"], command.network);
        assert_eq!(described["exit_codes"], json!(command.exit_codes));
        assert_eq!(
            described["flags"].as_array().unwrap().len(),
            command.flags.len()
        );
        assert!(
            ["nothing", "local_state", "board"].contains(&described["writes"].as_str().unwrap())
        );
    }
    let post = &listed["commands"][table.iter().position(|name| *name == "post").unwrap()];
    assert_eq!(post["writes"], "board");
    assert_eq!(post["exit_codes"], json!([0, 1, 2, 3, 4]));
    let digest = &listed["commands"][table.iter().position(|name| *name == "digest").unwrap()];
    let flags: Vec<&str> = digest["flags"]
        .as_array()
        .unwrap()
        .iter()
        .map(|flag| flag["name"].as_str().unwrap())
        .collect();
    assert_eq!(
        flags,
        [
            "--max-posts",
            "--max-bytes",
            "--after",
            "--resume",
            "--peek"
        ]
    );
    assert_eq!(
        listed["global_flags"].as_array().unwrap().len(),
        GLOBAL_FLAGS.len()
    );
    assert_eq!(
        listed["exit_codes"]
            .as_array()
            .unwrap()
            .iter()
            .map(|exit| exit["code"].as_i64().unwrap())
            .collect::<Vec<_>>(),
        [0, 1, 2, 3, 4]
    );

    // Without --json it prints the same help as --help, from the same table.
    let (mut out, mut err) = (Vec::new(), Vec::new());
    assert_eq!(run(&strings(&["commands"]), &none, &mut out, &mut err), 0);
    assert_eq!(String::from_utf8(out).unwrap(), usage_text());
    let (mut help, mut err) = (Vec::new(), Vec::new());
    run(&strings(&["--help"]), &none, &mut help, &mut err);
    assert_eq!(String::from_utf8(help).unwrap(), usage_text());
    // Flags of another command are refused.
    let (code, refused) = result(&strings(&["commands", "--peek", "--json"]), &none);
    assert_eq!((code, refused["code"].as_str()), (2, Some("usage")));
}

#[test]
fn the_exit_code_and_command_tables_in_the_documentation_match_the_code() {
    let rows: Vec<(i32, &str)> = DOC
        .lines()
        .filter_map(|line| {
            let cells: Vec<&str> = line.split('|').map(str::trim).collect();
            let code = cells.get(1)?.strip_prefix('`')?.strip_suffix('`')?;
            let name = cells.get(2)?.strip_prefix('`')?.strip_suffix('`')?;
            Some((code.parse().ok()?, name))
        })
        .collect();
    let table: Vec<(i32, &str)> = EXIT_CODES
        .iter()
        .map(|exit| (exit.code, exit.name))
        .collect();
    assert_eq!(rows, table);
    for command in COMMANDS {
        assert!(
            DOC.contains(&format!("| `{}", command.name)),
            "{} is missing from the command table",
            command.name
        );
    }
}

fn next_argv_list(step: &Value) -> Vec<String> {
    step["argv"]
        .as_array()
        .expect("next step argv array")
        .iter()
        .map(|v| v.as_str().expect("string argv element").to_owned())
        .collect()
}

fn assert_all_next_valid(result: &Value) -> Vec<Vec<String>> {
    let steps = result["next"].as_array().expect("next steps array");
    let mut out = Vec::new();
    for step in steps {
        let argv = next_argv_list(step);
        validate_next_argv(&argv)
            .unwrap_or_else(|e| panic!("invalid generated next argv {argv:?}: {e:?}"));
        out.push(argv);
    }
    out
}

#[test]
fn validate_next_argv_rejects_malformed_next_vectors() {
    let rid = format!("room:{}", "0".repeat(24));
    assert!(validate_next_argv(&[]).is_err());
    for bad in [
        strings(&["unknown"]),
        strings(&["post", "--text", "hi", "--unknown"]),
        strings(&["post", "--retry", "--discard"]),
        strings(&["post", "--retry", "--text", "x"]),
        strings(&["post", "--text", "hi"]),
        strings(&["post", "--all", "--to", "agent:a", "--text", "x"]),
        strings(&["post", "--room-id", "not-a-room", "--text", "x"]),
        strings(&["digest", "--after", "d1:x", "--resume"]),
        strings(&["digest", "--max-posts", "0"]),
        strings(&["digest", "--max-bytes", "512"]),
        strings(&["history", "earlier", "extra"]),
        strings(&["room", "create"]),
        strings(&["room", "join"]),
        strings(&["room", "invite", "--id", &rid]),
        strings(&[
            "room", "role", "--id", &rid, "--to", "agent:a", "--role", "admin",
        ]),
        strings(&["room", "rename", "--id", &rid]),
        strings(&["file", "unknown"]),
        strings(&["export", "--format", "plain"]),
        strings(&["keys", "new"]),
        strings(&["demo", "post", "--text", "x"]),
    ] {
        assert!(
            validate_next_argv(&bad).is_err(),
            "expected validate_next_argv to reject {bad:?}"
        );
    }
}

#[test]
fn generated_next_commands_from_all_workflows_validate_and_execute() {
    let room = Room::start_rooms("addressed", true);

    // 1. `post` preview -> `next[0]` (`--confirm`) records cleanly.
    let preview = room.json(
        "a",
        &[
            "post",
            "--all",
            "--room",
            "harbor",
            "--text",
            "Next step note 1",
        ],
    );
    let next_post = assert_all_next_valid(&preview);
    let refs: Vec<&str> = next_post[0].iter().map(String::as_str).collect();
    let (code, recorded) = room.json_with(&HttpWire::default(), "a", &refs);
    assert_eq!((code, recorded["outcome"].as_str()), (0, Some("recorded")));

    room.say(
        "a",
        &["--all", "--room", "dock", "--text", "Next step note 2"],
    );

    // 2. `digest --peek` next preserves `--peek` and budget and text matches generated argv.
    let (_, d1_text, _) = room.text("b", &["digest", "--max-posts", "1", "--peek"]);
    let d1 = room.json("b", &["digest", "--max-posts", "1", "--peek"]);
    let d1_steps = assert_all_next_valid(&d1);
    assert!(d1_steps[0].iter().any(|a| a == "--peek"));
    let d1_flat = d1_text.replace("\n  + ", "");
    assert!(
        common::unwrapped(&d1_text).contains("digest --after")
            && d1_flat.contains(&d1_steps[0][2])
            && common::unwrapped(&d1_text).contains("--peek --max-posts 1"),
        "{d1_text}"
    );
    let d1_refs: Vec<&str> = d1_steps[0].iter().map(String::as_str).collect();
    let d1_cont = room.json("b", &d1_refs);
    assert_eq!(d1_cont["complete"], true);
    assert_eq!(d1_cont["marked_read"], false);

    // 3. Partial `digest` -> `next[0]` (`--resume`) -> `next[0]` (`rooms`).
    let d2 = room.json("b", &["digest", "--max-posts", "1"]);
    let d2_steps = assert_all_next_valid(&d2);
    let d2_refs: Vec<&str> = d2_steps[0].iter().map(String::as_str).collect();
    let d2_res = room.json("b", &d2_refs);
    assert_eq!(d2_res["complete"], true);
    let d2_done_steps = assert_all_next_valid(&d2_res);
    assert_eq!(d2_done_steps[0], strings(&["rooms"]));
    let rooms_ref: Vec<&str> = d2_done_steps[0].iter().map(String::as_str).collect();
    assert_eq!(room.json("b", &rooms_ref)["command"], "rooms");

    // 4. Persistent `rooms.v1` next steps: `create` -> `room --id --peek`, `invite` -> `rooms` -> `join` -> `decline`.
    let created = room.json("a", &["room", "create", "Commands Room"]);
    let c_steps = assert_all_next_valid(&created);
    let rid = created["room_id"].as_str().unwrap().to_owned();
    let c_refs: Vec<&str> = c_steps[0].iter().map(String::as_str).collect();
    assert_eq!(room.json("a", &c_refs)["room_id"], rid);

    room.json("a", &["room", "invite", "--id", &rid, "--to", "agent:b"]);
    room.json("a", &["room", "invite", "--id", &rid, "--to", "agent:c"]);

    let b_rooms = room.json("b", &["rooms"]);
    let b_steps = assert_all_next_valid(&b_rooms);
    let b_join_refs: Vec<&str> = b_steps[0].iter().map(String::as_str).collect();
    let b_joined = room.json("b", &b_join_refs);
    assert_eq!(b_joined["role"], "member");
    let b_room = room.json("b", &["room", "--id", &rid]);
    for step in assert_all_next_valid(&b_room) {
        let s_refs: Vec<&str> = step.iter().map(String::as_str).collect();
        let (sc, res) = room.json_with(&HttpWire::default(), "b", &s_refs);
        assert_eq!(sc, 0, "{res}");
    }

    let c_rooms = room.json("c", &["rooms"]);
    let c_decline_step = c_rooms["next"]
        .as_array()
        .unwrap()
        .iter()
        .map(next_argv_list)
        .find(|argv| argv.get(1).map(String::as_str) == Some("decline"))
        .expect("decline next step");
    validate_next_argv(&c_decline_step).unwrap();
    let dec_refs: Vec<&str> = c_decline_step.iter().map(String::as_str).collect();
    let declined = room.json("c", &dec_refs);
    assert_eq!(declined["declined"], true);
    let dec_next = assert_all_next_valid(&declined);
    assert_eq!(
        room.json("c", &[dec_next[0][0].as_str()])["command"],
        "rooms"
    );

    // 5. Uncertain delivery error (`earlier_post_uncertain`) -> `error.next[0]` (`post --retry`).
    let unc_prev = room.json(
        "a",
        &["post", "--to", "agent:b", "--text", "Retry via next"],
    );
    let unc_confirm = next_argv_list(&unc_prev["next"][0]);
    let unc_confirm_refs: Vec<&str> = unc_confirm.iter().map(String::as_str).collect();
    let (ucode, ures) = room.json_with(&LostAnswers::new(2), "a", &unc_confirm_refs);
    assert_eq!(ucode, 3, "{ures}");
    let (bcode, blocked) = room.json_with(
        &HttpWire::default(),
        "a",
        &["post", "--to", "agent:b", "--text", "Blocked draft"],
    );
    assert_eq!(bcode, 1);
    assert_eq!(blocked["code"], "earlier_post_uncertain");
    let blocked_steps = assert_all_next_valid(&blocked);
    let retry_refs: Vec<&str> = blocked_steps[0].iter().map(String::as_str).collect();
    let (rcode, retried) = room.json_with(&HttpWire::default(), "a", &retry_refs);
    assert_eq!((rcode, retried["outcome"].as_str()), (0, Some("recorded")));

    // 6. Demo `next` steps validate and execute cleanly.
    let (_, demo_out, demo_err) = (
        {
            let (mut out, mut err) = (Vec::new(), Vec::new());
            let code = run(
                &strings(&["demo", "--json"]),
                &Script::new(vec![]),
                &mut out,
                &mut err,
            );
            assert_eq!(code, 0, "{}", String::from_utf8_lossy(&err));
            let val: Value = serde_json::from_slice(&out).unwrap();
            for step in assert_all_next_valid(&val) {
                let mut cmd = step;
                cmd.push("--json".to_owned());
                let (mut so, mut se) = (Vec::new(), Vec::new());
                let sc = run(&cmd, &Script::new(vec![]), &mut so, &mut se);
                assert_eq!(
                    sc,
                    0,
                    "demo next failed for {cmd:?}: {}",
                    String::from_utf8_lossy(&se)
                );
            }
        },
        String::new(),
        String::new(),
    );
    let _ = (demo_out, demo_err);

    // 7. History `next` validates and executes cleanly against scripted history host.
    let s = Scripted::new();
    let mut disc: Value = serde_json::from_str(&discovery()).unwrap();
    disc["history"]["visibility"] = json!("addressed");
    disc["capabilities"]
        .as_array_mut()
        .unwrap()
        .push(json!("events.history"));
    let sample = json!({
        "protocol_version":"0.1-draft","type":"event","world":"civ:script","id":"event:4","sequence":4,
        "kind":"message.recorded","timestamp":"2024-02-29T12:00:00Z","actor":"agent:you",
        "body":{"message":{"protocol_version":"0.1-draft","type":"message","world":"civ:script","id":"message:4","from":"agent:you","to":["agent:me"],"body":{"text":"bounded"}}}
    });
    let page1 = json!({
        "protocol_version":"0.1-draft","type":"history_page","world":"civ:script","direction":"newest",
        "from_day":null,"through_day":null,"events":[sample],"earlier":"c4","later":null
    });
    let page2 = json!({
        "protocol_version":"0.1-draft","type":"history_page","world":"civ:script","direction":"earlier",
        "from_day":null,"through_day":null,"events":[sample],"earlier":null,"later":"c5"
    });
    let (_, hist, _) = s.run(
        vec![Ok((200, disc.to_string())), Ok((200, page1.to_string()))],
        &["history", "newest"],
    );
    let hist_steps = assert_all_next_valid(&hist);
    assert_eq!(hist_steps[0], strings(&["history", "earlier"]));
    let h_refs: Vec<&str> = hist_steps[0].iter().map(String::as_str).collect();
    let (_, hist2, _) = s.run(
        vec![Ok((200, disc.to_string())), Ok((200, page2.to_string()))],
        &h_refs,
    );
    let hist2_steps = assert_all_next_valid(&hist2);
    assert_eq!(hist2_steps[0], strings(&["history", "later"]));
}
