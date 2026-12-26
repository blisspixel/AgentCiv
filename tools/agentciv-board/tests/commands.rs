//! The command table: every command in it is run by the line face on both kinds of board,
//! `commands --json` lists exactly the table, and the exit code table in
//! `docs/BOARD_CLIENT.md` matches the code.

mod common;

use agentciv_board::cli::{run, usage_text};
use agentciv_board::commands::{COMMANDS, EXIT_CODES, GLOBAL_FLAGS};
use agentciv_board::http::{Method, Wire, WireError};
use common::{Script, Scripted, discovery, page, strings};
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
