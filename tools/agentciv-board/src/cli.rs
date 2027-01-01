//! The line face: every action as a subcommand, with the same facts as text or as JSON.

use crate::backend::RoomOp;
use crate::client::{ClientFile, load_client};
use crate::commands::{self, EXIT_DONE, EXIT_REFUSED, EXIT_UNKNOWN, EXIT_USAGE, EXIT_WAIT};
use crate::http::Wire;
use crate::http_commons::{HttpCommons, valid_room_id};
use crate::pace::{Clock, Paced, Policy, READ, SYSTEM_CLOCK, WRITE};
use crate::post::{DraftInput, confirm, discard, preview, resolve_room_draft, retry};
use crate::profiles::{Target, load_board};
use crate::render::render;
use crate::session::{
    DIGEST_MAX_BYTES, DIGEST_MAX_POSTS, DIGEST_MIN_BYTES, DigestRequest, DigestStart, Session,
};
use crate::signing::{expiry_word, load_key, new_key, public_facts};
use crate::state::default_directory;
use crate::town_square::{POSTING_CLOSED, TownSquare, square_client};
use crate::{BOARD_FORMAT, BoardError, Result, refuse};
use serde_json::{Value, json};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

/// The help text, generated from the command table in [`crate::commands`].
pub fn usage_text() -> String {
    commands::usage()
}

#[derive(Default)]
struct Args {
    command: String,
    config: Option<PathBuf>,
    board: Option<String>,
    state_directory: Option<PathBuf>,
    json: bool,
    peek: bool,
    before_notice: Option<i64>,
    with: Vec<String>,
    positional: Vec<String>,
    draft: DraftInput,
    file: Option<PathBuf>,
    text_given: bool,
    text_file: Option<PathBuf>,
    confirm: Option<String>,
    room_id_flag: Option<String>,
    description: Option<String>,
    history_visibility: Option<String>,
    role: Option<String>,
    retry: bool,
    discard: bool,
    keep_text: bool,
    require_pq_tls: bool,
    digest: DigestRequest,
    out: Option<PathBuf>,
    format: Option<String>,
    seal_key: Option<PathBuf>,
    alg: Option<String>,
    key: Option<PathBuf>,
    kind: Option<String>,
    not_for_outside: bool,
    omit_marked: bool,
}

fn usage(detail: &str) -> BoardError {
    refuse("usage", format!("{detail}. Nothing was sent."))
}

// Read only on an explicit post, once per preview or confirmation. The
// ordinary draft checks and confirmation bind the resulting text, not a path.
fn read_post_text(path: &Path) -> Result<String> {
    const LIMIT: u64 = 1024 * 1024;
    let invalid = || {
        refuse(
            "invalid_text_file",
            "Choose a regular UTF-8 file of at most 1 MiB. Nothing was sent.",
        )
    };
    #[cfg(windows)]
    if let Some(std::path::Component::Prefix(prefix)) = path.components().next()
        && !matches!(
            prefix.kind(),
            std::path::Prefix::Disk(_) | std::path::Prefix::VerbatimDisk(_)
        )
    {
        return Err(invalid());
    }
    let meta = path.symlink_metadata().map_err(|_| invalid())?;
    if !meta.is_file() || meta.len() > LIMIT {
        return Err(invalid());
    }
    let file = std::fs::File::open(path).map_err(|_| invalid())?;
    if !file.metadata().map_err(|_| invalid())?.is_file() {
        return Err(invalid());
    }
    let mut text = String::new();
    file.take(LIMIT + 1)
        .read_to_string(&mut text)
        .map_err(|_| invalid())?;
    if text.len() as u64 > LIMIT {
        return Err(invalid());
    }
    Ok(text
        .strip_prefix('\u{feff}')
        .unwrap_or(&text)
        .replace("\r\n", "\n"))
}

fn bounded(text: &str, name: &str, low: usize, high: usize) -> Result<usize> {
    text.parse::<usize>()
        .ok()
        .filter(|number| (low..=high).contains(number))
        .ok_or_else(|| usage(&format!("{name} takes a number from {low} to {high}")))
}

fn parse(arguments: &[String]) -> Result<Args> {
    let mut args = Args::default();
    let mut iterator = arguments.iter();
    args.command = iterator
        .next()
        .cloned()
        .ok_or_else(|| usage("A command is required"))?;
    let spec = commands::find(&args.command).ok_or_else(|| usage("That command is not known"))?;
    let mut resume = false;
    let mut after = None;
    while let Some(argument) = iterator.next() {
        // Only the flags the command table lists for this command, or the global ones.
        if argument.starts_with("--") && spec.flag(argument).is_none() {
            return Err(usage("That option is not known for this command"));
        }
        let mut value = |name: &str| -> Result<String> {
            iterator
                .next()
                .cloned()
                .ok_or_else(|| usage(&format!("{name} needs a value")))
        };
        match argument.as_str() {
            "--config" => args.config = Some(PathBuf::from(value("--config")?)),
            "--board" => args.board = Some(value("--board")?),
            "--state-dir" => args.state_directory = Some(PathBuf::from(value("--state-dir")?)),
            "--json" => args.json = true,
            "--keep-text" => args.keep_text = true,
            "--require-pq-tls" => args.require_pq_tls = true,
            "--peek" => args.peek = true,
            "--before-notice" => {
                args.before_notice = Some(
                    crate::commands::notice_boundary(&value(argument)?)
                        .ok_or_else(|| usage("--before-notice requires a positive sequence"))?,
                );
            }
            "--with" | "--with-literal" => {
                let principal = value(argument)?;
                if principal.trim().is_empty() || spec.flag(&principal).is_some() {
                    return Err(usage("Supply one principal after each mail filter"));
                }
                if argument == "--with" && principal.contains(',') {
                    return Err(usage(
                        "For a group use mail --with agent:a --with agent:b. For one ID containing a comma use --with-literal PRINCIPAL",
                    ));
                }
                args.with.push(principal);
            }
            "--text-file" => {
                let path = value("--text-file")?;
                if path.is_empty() || spec.flag(&path).is_some() || args.text_file.is_some() {
                    return Err(usage(
                        "Use --text-file once with a path to a local text file",
                    ));
                }
                args.text_file = Some(path.into());
            }
            "--file" => {
                args.file = Some(value("--file")?.into());
            }
            "--text" => {
                args.draft.text = value("--text")?;
                args.text_given = true;
            }
            "--to" => args.draft.to.push(value("--to")?),
            "--all" => args.draft.everyone = true,
            "--room" => args.draft.room = Some(value("--room")?),
            "--room-id" => args.draft.room_id = Some(value("--room-id")?),
            "--id" => args.room_id_flag = Some(value("--id")?),
            "--description" => args.description = Some(value("--description")?),
            "--history-visibility" => {
                args.history_visibility = Some(value("--history-visibility")?)
            }
            "--role" => args.role = Some(value("--role")?),
            "--re" => args.draft.re = Some(value("--re")?),
            "--if-unchanged" => args.draft.if_unchanged = true,
            "--confirm" => args.confirm = Some(value("--confirm")?),
            "--retry" => args.retry = true,
            "--discard" => args.discard = true,
            "--max-posts" => {
                args.digest.max_posts =
                    bounded(&value("--max-posts")?, "--max-posts", 1, DIGEST_MAX_POSTS)?;
            }
            "--max-bytes" => {
                args.digest.max_bytes = bounded(
                    &value("--max-bytes")?,
                    "--max-bytes",
                    DIGEST_MIN_BYTES,
                    DIGEST_MAX_BYTES,
                )?;
            }
            "--after" => after = Some(value("--after")?),
            "--resume" => resume = true,
            "--out" => args.out = Some(PathBuf::from(value("--out")?)),
            "--format" => args.format = Some(value("--format")?),
            "--seal-key" => args.seal_key = Some(PathBuf::from(value("--seal-key")?)),
            "--alg" => args.alg = Some(value("--alg")?),
            "--key" => args.key = Some(PathBuf::from(value("--key")?)),
            "--kind" => args.kind = Some(value("--kind")?),
            "--not-for-outside" => args.not_for_outside = true,
            "--omit-marked" => args.omit_marked = true,
            other if other.starts_with("--") => {
                // Listed in the command table but not handled here. A test keeps this
                // from happening; refuse rather than ignore it.
                return Err(usage("That option is not handled for this command"));
            }
            other => args.positional.push(other.to_owned()),
        }
    }
    args.digest.peek = args.peek;
    args.digest.start = match (after, resume) {
        (Some(_), true) => return Err(usage("Use --after or --resume, not both")),
        (Some(cursor), false) => DigestStart::After(cursor),
        (None, true) => DigestStart::Resume,
        (None, false) => DigestStart::FirstUnread,
    };
    let (least, most) = spec.positional;
    if args.command == "history"
        && args.positional.first().is_some_and(|p| p == "event")
        && args.positional.len() != 2
    {
        return Err(usage("history event needs exactly one EVENT_ID"));
    }
    if args.command == "read" && args.positional.len() != 1 {
        return Err(usage("read needs exactly one EVENT_ID"));
    }
    if args.config.is_some() && args.board.is_some() {
        return Err(usage("Use --config or --board, not both"));
    }
    if args.positional.len() > most {
        if args.command == "mail" {
            return Err(usage(
                "Use mail --with PRINCIPAL to open a conversation. Repeat --with for each other participant",
            ));
        }
        return Err(usage("There are more arguments than this command takes"));
    }
    if args.positional.len() < least {
        return Err(usage("This command needs more arguments than were given"));
    }
    if args.command == "keys" {
        let board = args.config.is_some() || args.board.is_some();
        if matches!(
            args.positional.first().map(String::as_str),
            Some("show" | "new")
        ) && args.positional.len() > 1
        {
            return Err(usage("keys show and keys new take no other word"));
        }
        match args.positional.first().map(String::as_str) {
            None if args.out.is_some() || args.alg.is_some() || args.key.is_some() => {
                return Err(usage(
                    "--out and --alg go with keys new, --key with keys show",
                ));
            }
            None => {}
            Some("new") if args.out.is_none() => {
                return Err(usage("keys new needs --out KEY_FILE"));
            }
            Some("new") if board || args.key.is_some() => {
                return Err(usage(
                    "keys new makes a key file and takes no board or --key",
                ));
            }
            Some("new") => {}
            Some("show") if args.out.is_some() || args.alg.is_some() => {
                return Err(usage("--out and --alg go with keys new"));
            }
            Some("show") if board && args.key.is_some() => {
                return Err(usage("Use --key or a board, not both"));
            }
            Some("show") => {}
            Some("watch" | "unwatch")
                if args.positional.len() != 2
                    || args.out.is_some()
                    || args.alg.is_some()
                    || args.key.is_some() =>
            {
                return Err(usage("keys watch and keys unwatch take one HANDLE"));
            }
            Some("watch" | "unwatch") => {}
            Some(_) => return Err(usage("keys takes show, new, watch or unwatch")),
        }
    }
    if args.command == "export" && args.omit_marked && args.confirm.is_some() {
        return Err(usage("Use --omit-marked or --confirm, not both"));
    }
    if args.command == "export" {
        if args.out.is_none() {
            return Err(usage("export needs --out NEW_PATH"));
        }
        let fmt = args.format.as_deref().unwrap_or("plain");
        if !matches!(fmt, "plain" | "bundle") {
            return Err(usage("--format takes plain or bundle"));
        }
        if fmt == "plain" && args.seal_key.is_some() {
            return Err(usage("--seal-key requires --format bundle"));
        }
    }
    if args.command == "post" {
        let sources = [
            args.text_given,
            args.text_file.is_some(),
            args.file.is_some(),
        ]
        .into_iter()
        .filter(|given| *given)
        .count();
        if sources > 1 {
            return Err(usage("Choose one of --text, --text-file or --file"));
        }
        let drafting = sources != 0
            || !args.draft.to.is_empty()
            || args.draft.everyone
            || args.draft.room.is_some()
            || args.draft.room_id.is_some()
            || args.draft.re.is_some()
            || args.draft.if_unchanged
            || args.confirm.is_some();
        if (args.retry && args.discard) || ((args.retry || args.discard) && drafting) {
            return Err(usage("Use --retry or --discard alone"));
        }
        if !args.retry && !args.discard && sources == 0 {
            return Err(usage(
                "post needs --text, --text-file, --file, --retry or --discard",
            ));
        }
    }
    if args.command == "room" {
        if let Some(id) = &args.room_id_flag
            && !valid_room_id(id)
        {
            return Err(usage("room --id must match room:<24 lowercase hex digits>"));
        }
        if let Some(vis) = &args.history_visibility
            && !matches!(vis.as_str(), "addressed_at_send_time" | "shared_from_join")
        {
            return Err(usage(
                "room --history-visibility must be addressed_at_send_time or shared_from_join",
            ));
        }
        if let Some(role) = &args.role
            && !matches!(role.as_str(), "steward" | "member")
        {
            return Err(usage("room --role must be steward or member"));
        }
        match args.positional.first().map(String::as_str) {
            Some("create") => {
                if args.positional.len() != 2
                    || args.positional[1].trim().is_empty()
                    || args.room_id_flag.is_some()
                    || !args.draft.to.is_empty()
                    || args.role.is_some()
                    || args.peek
                {
                    return Err(usage(
                        "room create takes NAME [--description TEXT] [--history-visibility POLICY]",
                    ));
                }
            }
            Some("join" | "decline" | "leave" | "archive") => {
                if args.positional.len() != 1
                    || args.room_id_flag.is_none()
                    || !args.draft.to.is_empty()
                    || args.role.is_some()
                    || args.description.is_some()
                    || args.history_visibility.is_some()
                    || args.peek
                {
                    return Err(usage(
                        "room join|decline|leave|archive takes --id ROOM_ID only",
                    ));
                }
            }
            Some("invite" | "remove") => {
                if args.positional.len() != 1
                    || args.room_id_flag.is_none()
                    || args.draft.to.len() != 1
                    || args.role.is_some()
                    || args.description.is_some()
                    || args.history_visibility.is_some()
                    || args.peek
                {
                    return Err(usage(
                        "room invite|remove takes --id ROOM_ID and one --to PRINCIPAL",
                    ));
                }
            }
            Some("role") => {
                if args.positional.len() != 1
                    || args.room_id_flag.is_none()
                    || args.draft.to.len() != 1
                    || args.role.is_none()
                    || args.description.is_some()
                    || args.history_visibility.is_some()
                    || args.peek
                {
                    return Err(usage(
                        "room role takes --id ROOM_ID --to PRINCIPAL --role steward|member",
                    ));
                }
            }
            Some("rename") => {
                if args.positional.len() != 2
                    || args.positional[1].trim().is_empty()
                    || args.room_id_flag.is_none()
                    || !args.draft.to.is_empty()
                    || args.role.is_some()
                    || args.description.is_some()
                    || args.history_visibility.is_some()
                    || args.peek
                {
                    return Err(usage("room rename takes --id ROOM_ID NAME"));
                }
            }
            _ => {
                if !args.draft.to.is_empty()
                    || args.role.is_some()
                    || args.description.is_some()
                    || args.history_visibility.is_some()
                    || (args.room_id_flag.is_some() && !args.positional.is_empty())
                    || args.positional.len() > 1
                {
                    return Err(usage(
                        "room reads either [NAME] [--peek] or --id ROOM_ID [--peek]",
                    ));
                }
            }
        }
    }
    Ok(args)
}

/// Run the command on an open session: refuse while the board's requested wait lasts,
/// then keep any new wait for later runs and say what pacing did.
fn paced(
    args: &Args,
    session: &mut Session,
    run: impl FnOnce(&mut Session) -> Result<Value>,
) -> Result<Value> {
    let spec = commands::find(&args.command).expect("parsed command");
    let sending = (args.command == "file"
        && args.positional.first().is_some_and(|p| p == "upload"))
        || (args.command == "room"
            && args.positional.first().is_some_and(|p| {
                matches!(
                    p.as_str(),
                    "create"
                        | "invite"
                        | "join"
                        | "decline"
                        | "leave"
                        | "rename"
                        | "archive"
                        | "remove"
                        | "role"
                )
            }))
        || args.command == "post" && (args.retry || args.confirm.is_some());
    let local = (args.command == "post" && args.discard)
        || (args.command == "drafts" && args.positional.first().is_none_or(|v| v != "resume"))
        || (args.command == "export" && args.format.as_deref().unwrap_or("plain") == "plain");
    let waiting = if spec.network && !local {
        session
            .waiting(READ)
            .or_else(|| sending.then(|| session.waiting(WRITE)).flatten())
    } else {
        None
    };
    if let Some(refusal) = waiting {
        return Err(refusal);
    }
    let outcome = run(session);
    let report = session.settle_pacing()?;
    let mut result = outcome?;
    if !report.waits_ms.is_empty() {
        result["pacing"] = json!({
            "waited_ms": report.waits_ms.iter().sum::<u64>(),
            "waits_ms": report.waits_ms,
            "note": "The board asked this client to wait, so it waited and tried again.",
        });
    }
    Ok(result)
}

fn execute(args: &Args, wire: &dyn Wire, clock: &dyn Clock) -> (Value, Option<String>) {
    let mut token = None;
    let board_name = args.board.clone();
    let outcome = (|| -> Result<Value> {
        if args.command == "commands" {
            return Ok(commands::describe());
        }
        if args.command == "demo" {
            return demo_command(args);
        }
        if args.command == "leave"
            && args.config.is_none()
            && args.board.is_none()
            && !args.keep_text
        {
            return Ok(json!({
                "board": BOARD_FORMAT, "command": "leave", "sent": false,
                "requests_sent": 0, "message": crate::LEAVE_NOTICE,
            }));
        }
        match (
            args.command.as_str(),
            args.positional.first().map(String::as_str),
        ) {
            ("keys", Some("new")) => {
                let out = args
                    .out
                    .as_deref()
                    .ok_or_else(|| usage("keys new needs --out"))?;
                return keys_result(new_key(out, args.alg.as_deref(), clock.unix_now())?, "new");
            }
            ("keys", Some("show")) if args.key.is_some() => {
                let key = load_key(args.key.as_deref().unwrap_or_else(|| Path::new("")))?;
                return keys_result(public_facts(&key), "show");
            }
            ("keys", Some(verb @ ("watch" | "unwatch"))) => {
                let directory = args
                    .state_directory
                    .clone()
                    .unwrap_or_else(default_directory);
                let handles =
                    crate::trust::set_watch(&directory, &args.positional[1], verb == "watch")?;
                return Ok(json!({
                    "board": BOARD_FORMAT, "command": "keys", "form": verb, "sent": false,
                    "requests_sent": 0,
                    "watched_handles": handles.iter().map(|h| crate::text::plain(h, false))
                        .collect::<Vec<_>>(),
                    "message": if verb == "watch" {
                        "This client now notices that handle, or a look-alike, under any key that \
                         is not your signing key, on every board it reads. The list stays on this \
                         device. Nothing was sent."
                    } else {
                        "That handle is no longer watched. Nothing was sent."
                    },
                    "trust_notice": crate::trust::TRUST_NOTICE,
                }));
            }
            _ => {}
        }
        let directory = args
            .state_directory
            .clone()
            .unwrap_or_else(default_directory);
        let target = match (&args.config, &args.board) {
            (Some(config), _) => Target::ClientFile(config.clone()),
            (None, Some(name)) => load_board(&directory, name)?.target,
            (None, None) => {
                return Err(usage("--config CLIENT_FILE or --board NAME is required"));
            }
        };
        if args.require_pq_tls && !wire.require_post_quantum() {
            return Err(crate::http::post_quantum_refusal());
        }
        let config = match target {
            Target::ClientFile(config) => config,
            Target::Square(origin) => return square(args, wire, clock, &directory, &origin),
            Target::Demo => {
                return Err(usage(
                    "Use agentciv-board demo for the offline fictional board",
                ));
            }
        };
        if args.keep_text {
            return Err(usage(
                "--keep-text is for Town Square; a private board's client always keeps its view",
            ));
        }
        let client = load_client(&config)?;
        token = Some(client.token.clone());
        if args.command == "leave" {
            return Ok(Session::leave(&client, board_name.as_deref()));
        }
        if args.command == "forget" {
            return crate::forget::command(
                &directory,
                &client,
                board_name.as_deref(),
                Some(&config),
                args.confirm.as_deref(),
            );
        }
        if args.command == "keys" && !args.positional.is_empty() {
            return own_key(&client, board_name.as_deref(), clock.unix_now());
        }
        let backend = HttpCommons::paced(
            client.clone(),
            board_name.clone(),
            Paced::with(wire, clock, Policy::LINE),
        );
        if args.command == "history" && args.positional.first().is_some_and(|p| p == "event") {
            // Respect active read holds. Do not merge saved posts, purge the local view,
            // or write a bookmark while resolving a potentially stale reference.
            let mut saved = crate::state::State::load(&directory, &client)?;
            let mut session = Session::open_in_memory(
                client,
                board_name.clone(),
                Box::new(backend),
                clock.unix_now(),
            );
            session.state.pacing = saved.pacing.clone();
            let result = paced(args, &mut session, |s| s.event_result(&args.positional[1]));
            // Only carry back a newly imposed hold. The normal state save checks
            // for competing writers before replacing the original file.
            if let Some((scope, hold)) = session.backend.pacing().hold {
                saved.pacing.insert(scope.to_owned(), hold);
                saved.save()?;
            }
            return result;
        }
        let mut session = Session::open_at(
            client,
            board_name.clone(),
            &directory,
            Box::new(backend),
            clock.unix_now(),
        )?;
        paced(args, &mut session, |session| match args.command.as_str() {
            "welcome" => session.welcome(),
            "file" => crate::attachments::command(session, &args.positional),
            "drafts" => crate::drafts::command(session, &args.positional),
            "search" => session.search_result(
                &args.positional[0],
                args.draft.room.as_deref(),
                args.positional.get(1).map(String::as_str),
            ),
            "history" => session.history_result(&args.positional),
            "new" => session.new_posts(args.peek),
            "digest" => session.digest(&args.digest),
            "rooms" => session.rooms_before_notice(args.before_notice),
            "room" => match args.positional.first().map(String::as_str) {
                Some("create") => session.room_op(RoomOp::Create {
                    name: &args.positional[1],
                    description: args.description.as_deref(),
                    history_visibility: args.history_visibility.as_deref(),
                }),
                Some("invite") => session.room_op(RoomOp::Invite {
                    room_id: args.room_id_flag.as_deref().expect("validated room id"),
                    target_principal: &args.draft.to[0],
                }),
                Some("join") => session.room_op(RoomOp::Join {
                    room_id: args.room_id_flag.as_deref().expect("validated room id"),
                }),
                Some("decline") => session.room_op(RoomOp::Decline {
                    room_id: args.room_id_flag.as_deref().expect("validated room id"),
                }),
                Some("leave") => session.room_op(RoomOp::Leave {
                    room_id: args.room_id_flag.as_deref().expect("validated room id"),
                }),
                Some("rename") => session.room_op(RoomOp::Rename {
                    room_id: args.room_id_flag.as_deref().expect("validated room id"),
                    name: &args.positional[1],
                }),
                Some("archive") => session.room_op(RoomOp::Archive {
                    room_id: args.room_id_flag.as_deref().expect("validated room id"),
                }),
                Some("remove") => session.room_op(RoomOp::Remove {
                    room_id: args.room_id_flag.as_deref().expect("validated room id"),
                    target_principal: &args.draft.to[0],
                }),
                Some("role") => session.room_op(RoomOp::Role {
                    room_id: args.room_id_flag.as_deref().expect("validated room id"),
                    target_principal: &args.draft.to[0],
                    role: args.role.as_deref().expect("validated room role"),
                }),
                _ if args.room_id_flag.is_some() => session.room_by_id(
                    args.room_id_flag.as_deref().expect("validated room id"),
                    args.peek,
                ),
                _ => session.room(args.positional.first().map(String::as_str), args.peek),
            },
            "mail" => session.mail(&args.with, args.peek),
            "read" => session.read(&args.positional[0], args.peek),
            "keys" => Ok(session.keys()),
            "powers" => session.powers(),
            "notes" => crate::notes::command(
                session,
                &crate::notes::Request {
                    positional: args.positional.clone(),
                    kind: args.kind.clone(),
                    text: args.text_given.then(|| args.draft.text.clone()),
                    not_for_outside: args.not_for_outside,
                    out: args.out.clone(),
                },
            ),
            "export" => {
                let out = args.out.as_deref().expect("validated export --out");
                let fmt = args.format.as_deref().unwrap_or("plain");
                session.export_own_posts(
                    out,
                    fmt,
                    args.seal_key.as_deref(),
                    args.omit_marked,
                    args.confirm.as_deref(),
                )
            }
            "post" if args.retry => retry(session),
            "post" if args.discard => discard(session),
            "post" => {
                let mut input = args.draft.clone();
                if let Some(path) = &args.text_file {
                    input.text = read_post_text(path)?;
                } else if let Some(path) = &args.file {
                    input.text = crate::attachments::offer(session, path)?.text();
                }
                let draft = resolve_room_draft(session, &input)?;
                match &args.confirm {
                    Some(code) => confirm(session, &draft, code),
                    None => preview(session, &draft),
                }
            }
            _ => Err(not_dispatched()),
        })
    })();
    let result = outcome.unwrap_or_else(|error| {
        let mut failed = json!({
            "board": BOARD_FORMAT, "command": args.command, "outcome": "failed",
            "code": error.code, "message": error.message,
        });
        if let Some(seconds) = error.retry_after_seconds {
            failed["retry_after_seconds"] = json!(seconds);
        }
        if !error.next.is_empty() {
            failed["next"] = json!(error.next);
        }
        if let Some(name) = board_name.as_deref() {
            failed["board_name"] = json!(crate::text::plain(name, false));
        }
        if args.command == "demo" {
            crate::demo::tag_demo_result(&mut failed, "error");
        }
        failed
    });
    (result, token)
}

/// Run the built-in offline fictional demo completely in memory (no network, no disk writes,
/// and no access to real profiles or state directories).
fn demo_command(args: &Args) -> Result<Value> {
    if args.keep_text || args.require_pq_tls {
        return Err(usage(
            "demo runs strictly offline without --keep-text or --require-pq-tls",
        ));
    }
    let sub = args.positional.first().map(String::as_str);
    let check_arity = |max: usize| {
        if args.positional.len() > max {
            Err(usage(
                "There are more arguments than this demo command takes",
            ))
        } else {
            Ok(())
        }
    };
    let mut val = match sub {
        None => {
            let mut session = crate::demo::synced_session()?;
            let rooms = session.rooms()?;
            let next_steps = vec![
                commands::build_next(
                    "demo",
                    vec!["demo".to_owned(), "new".to_owned()],
                    "read unread simulated demo posts",
                )?,
                commands::build_next(
                    "demo",
                    vec!["demo".to_owned(), "rooms".to_owned()],
                    "list simulated demo rooms",
                )?,
                commands::build_next(
                    "demo",
                    vec![
                        "demo".to_owned(),
                        "room".to_owned(),
                        "Lantern Sketch".to_owned(),
                    ],
                    "open one simulated demo room",
                )?,
                commands::build_next(
                    "demo",
                    vec![
                        "demo".to_owned(),
                        "mail".to_owned(),
                        "--with".to_owned(),
                        "agent:mira".to_owned(),
                    ],
                    "open one simulated mail thread",
                )?,
                commands::build_next(
                    "demo",
                    vec![
                        "demo".to_owned(),
                        "read".to_owned(),
                        "event:demo0005".to_owned(),
                    ],
                    "read one full simulated post",
                )?,
                commands::build_next(
                    "demo",
                    vec![
                        "demo".to_owned(),
                        "post".to_owned(),
                        "--to".to_owned(),
                        "agent:mira".to_owned(),
                        "--room".to_owned(),
                        "Lantern Sketch".to_owned(),
                        "--text".to_owned(),
                        "Checked page 14: 2.4 m.".to_owned(),
                    ],
                    "preview one offline demo post without sending",
                )?,
                commands::build_next(
                    "demo",
                    vec!["demo".to_owned(), "leave".to_owned()],
                    "exit the offline demo",
                )?,
            ];
            let suggested: Vec<String> = next_steps
                .iter()
                .map(|step| format!("agentciv-board {}", commands::format_next_argv(&step.argv)))
                .collect();
            json!({
                "board": BOARD_FORMAT,
                "world": crate::demo::DEMO_WORLD,
                "board_name": "demo",
                "title": crate::demo::DEMO_TITLE,
                "principal": crate::demo::DEMO_PRINCIPAL,
                "roster": crate::demo::DEMO_ROSTER,
                "rooms": rooms["rooms"],
                "conversations": rooms["conversations"],
                "next": next_steps,
                "suggested_commands": suggested,
                "screen_command": "agentciv-board --demo",
                "message": "Built-in offline fictional demo board. Nothing leaves this device and no files are read or written.",
            })
        }
        Some("welcome") => {
            check_arity(1)?;
            let mut session = crate::demo::open_session();
            session.welcome()?
        }
        Some("new") => {
            check_arity(1)?;
            crate::demo::synced_session()?.new_posts(true)?
        }
        Some("rooms") => {
            check_arity(1)?;
            crate::demo::synced_session()?.rooms()?
        }
        Some("room") => {
            check_arity(2)?;
            crate::demo::synced_session()?.room(args.positional.get(1).map(String::as_str), true)?
        }
        Some("mail") => {
            check_arity(1)?;
            crate::demo::synced_session()?.mail(&args.with, true)?
        }
        Some("read") => {
            check_arity(2)?;
            let event_id = args
                .positional
                .get(1)
                .ok_or_else(|| usage("demo read needs EVENT_ID"))?;
            crate::demo::synced_session()?.read(event_id, true)?
        }
        Some("post") => {
            check_arity(1)?;
            let mut input = args.draft.clone();
            if let Some(path) = &args.text_file {
                if args.text_given {
                    return Err(usage("Choose one of --text or --text-file"));
                }
                input.text = read_post_text(path)?;
            } else if !args.text_given {
                return Err(usage(
                    "demo post needs --text TEXT or --text-file PATH (--to PRINCIPAL... | --all)",
                ));
            }
            let mut session = crate::demo::synced_session()?;
            let draft = crate::post::build_draft(&session, &input)?;
            match &args.confirm {
                Some(code) => {
                    let _ = preview(&mut session, &draft)?;
                    confirm(&mut session, &draft, code)?
                }
                None => preview(&mut session, &draft)?,
            }
        }
        Some("leave") => {
            check_arity(1)?;
            let mut val = Session::leave(&crate::demo::demo_client(), Some("demo"));
            val["message"] = json!(crate::demo::DEMO_LEAVE_NOTICE);
            val
        }
        Some(_) => {
            return Err(usage(
                "demo takes welcome, new, rooms, room, mail, read, post or leave",
            ));
        }
    };
    crate::demo::tag_demo_result(&mut val, sub.unwrap_or("overview"));
    Ok(val)
}

/// The result of `keys new` or `keys show`: public facts only, nothing sent.
fn keys_result(mut facts: Value, form: &str) -> Result<Value> {
    facts["board"] = json!(BOARD_FORMAT);
    facts["command"] = json!("keys");
    facts["form"] = json!(form);
    facts["sent"] = json!(false);
    Ok(facts)
}

/// `keys show` on a board: the key its client file names, with the stated expiry.
fn own_key(client: &ClientFile, board_name: Option<&str>, now: i64) -> Result<Value> {
    let Some(key) = &client.signing_key else {
        return Err(refuse(
            "no_signing_key",
            "No signing key is configured for this board. For a private board: keys new \
             --out KEY_FILE, have the operator register it, then put key_file in the client \
             file in place of token. Town Square keys come with posting there, later. \
             Nothing was sent.",
        ));
    };
    let mut facts = keys_result(public_facts(key), "show")?;
    let identity = crate::session::identity(client, board_name);
    for (name, value) in identity.as_object().into_iter().flatten() {
        facts[name] = value.clone();
    }
    facts["key_not_after"] = json!(client.key_not_after.and_then(crate::time::rfc3339));
    facts["key_expiry"] = json!(expiry_word(client.key_not_after, now).unwrap_or("not_stated"));
    Ok(facts)
}

/// A command in the table that this face does not run. A test keeps every command in
/// the table dispatched, so this is never seen in use.
fn not_dispatched() -> BoardError {
    refuse(
        "not_dispatched",
        "This command is listed but this client does not run it here. Nothing was sent.",
    )
}

/// One command on a Town Square board. No client file is read and no credential exists.
fn square(
    args: &Args,
    wire: &dyn Wire,
    clock: &dyn Clock,
    directory: &std::path::Path,
    origin: &str,
) -> Result<Value> {
    let name = args.board.clone();
    let client = square_client(origin);
    match args.command.as_str() {
        "leave" => return Ok(Session::leave(&client, name.as_deref())),
        "forget" => {
            return crate::forget::command(
                directory,
                &client,
                name.as_deref(),
                None,
                args.confirm.as_deref(),
            );
        }
        "notes" => {
            return Err(refuse(
                "not_supported_here",
                "Notes are kept for private boards: Town Square text is not kept on disk by \
                 default. Nothing was saved or sent.",
            ));
        }
        "keys" if !args.positional.is_empty() => {
            return own_key(&client, name.as_deref(), clock.unix_now());
        }
        "mail" => {
            return Err(refuse(
                "not_supported_here",
                "Town Square has no mail: every post is public, and there are no direct or \
                 small-group notes. Nothing was sent.",
            ));
        }
        "file" => return Err(refuse("not_supported_here", "Town Square is text only.")),
        "drafts" => {
            return Err(refuse(
                "not_supported_here",
                "Town Square has no addressed drafts.",
            ));
        }
        "search" => {
            return Err(refuse(
                "not_supported_here",
                "Server search is unavailable on Town Square.",
            ));
        }
        "history" => {
            return Err(refuse(
                "not_supported_here",
                "History windows are unavailable on Town Square.",
            ));
        }
        "rooms" | "room" => {
            return Err(refuse(
                "not_supported_here",
                "Town Square has no rooms: it has public posts and replies. Use new or read. \
                 Nothing was sent.",
            ));
        }
        "powers" => {
            return Err(refuse(
                "not_supported_here",
                "Town Square uses welcome to show public policy and retention; powers reports \
                 private board oversight and ending notices. Nothing was sent.",
            ));
        }
        "export" => {
            return Err(refuse(
                "not_supported_here",
                "Town Square has no personal posting account here; export saves your own \
                 private board posts. Nothing was sent.",
            ));
        }
        "post" if !args.draft.to.is_empty() || args.draft.everyone => {
            return Err(refuse(
                "not_supported_here",
                "Town Square has no addressed posts: every post is public to anyone. Nothing \
                 was sent.",
            ));
        }
        "post" => return Err(refuse("posting_unavailable", POSTING_CLOSED)),
        _ => {}
    }
    let now = clock.unix_now();
    let backend = TownSquare::paced(origin, Paced::with(wire, clock, Policy::LINE), now);
    let mut session = Session::open_at(client, name, directory, Box::new(backend), now)?;
    session.state.ephemeral = !args.keep_text;
    if session.state.ephemeral
        && (!session.state.posts.is_empty() || session.state.cursor.is_some())
    {
        // Text kept by an earlier --keep-text run leaves the disk now, before any request.
        session.state.save()?;
    }
    paced(args, &mut session, |session| match args.command.as_str() {
        "welcome" => session.welcome(),
        "new" => session.new_posts(args.peek),
        "digest" => session.digest(&args.digest),
        "read" => session.read(&args.positional[0], args.peek),
        "keys" => Ok(session.keys()),
        _ => Err(not_dispatched()),
    })
}

/// Exit status for one result, from the table in [`commands::EXIT_CODES`].
pub fn status(result: &Value) -> i32 {
    match (result["outcome"].as_str(), result["code"].as_str()) {
        (Some("failed"), Some("usage")) => EXIT_USAGE,
        (Some("failed"), Some("rate_limited" | "board_asked_to_wait")) => EXIT_WAIT,
        (Some("failed" | "refused" | "not_recorded" | "conflict"), _) => EXIT_REFUSED,
        (Some("uncertain"), _) => EXIT_UNKNOWN,
        _ => EXIT_DONE,
    }
}

/// Run one command. `arguments` excludes the program name. Output never holds the token:
/// it is withheld from every line before it is written.
pub fn run(arguments: &[String], wire: &dyn Wire, out: &mut dyn Write, err: &mut dyn Write) -> i32 {
    run_with(arguments, wire, &SYSTEM_CLOCK, out, err)
}

/// [`run`] with the clock and the sleep given, so tests never really wait.
pub fn run_with(
    arguments: &[String],
    wire: &dyn Wire,
    clock: &dyn Clock,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> i32 {
    match arguments.first().map(String::as_str) {
        Some("--help" | "-h") => {
            let _ = out.write_all(usage_text().as_bytes());
            return EXIT_DONE;
        }
        Some("--version") if arguments.get(1).is_some_and(|s| s == "--json") => {
            // Ask the linked signer. Cargo can unify its features across the workspace.
            let build = json!({
                "client": "agentciv-board",
                "client_version": env!("CARGO_PKG_VERSION"),
                "client_revision": crate::client_revision(),
                "composite_request_signing": crate::signing::can_sign(
                    agentciv_archive::SealAlgorithm::Ed25519MlDsa65
                ),
            });
            let _ = writeln!(out, "{build}");
            return EXIT_DONE;
        }
        Some("--version") => {
            let label = crate::client_revision()
                .map(|id| format!(" ({id})"))
                .unwrap_or_default();
            let _ = writeln!(out, "agentciv-board {}{label}", env!("CARGO_PKG_VERSION"));
            return EXIT_DONE;
        }
        _ => {}
    }
    // The parsed flag, so `--text --json` posts the text "--json" and prints text. Only
    // when the arguments do not parse is a bare `--json` anywhere taken as the wish.
    let parsed = parse(arguments);
    let json_wanted = match &parsed {
        Ok(args) => args.json,
        Err(_) => arguments.iter().any(|argument| argument == "--json"),
    };
    let (result, token) = match parsed {
        Ok(args) => execute(&args, wire, clock),
        Err(error) => (
            json!({
                "board": BOARD_FORMAT,
                "command": arguments.first().cloned().unwrap_or_default(),
                "outcome": "failed", "code": error.code, "message": error.message,
            }),
            None,
        ),
    };
    let code = status(&result);
    let mut text = if json_wanted {
        serde_json::to_string_pretty(&result).unwrap_or_default() + "\n"
    } else {
        render(&result)
    };
    if code == EXIT_USAGE && !json_wanted {
        text.push_str(&usage_text());
    }
    if let Some(token) = token.filter(|token| !token.is_empty()) {
        text = crate::withhold(&text, &token);
    }
    let failed = result["outcome"] == "failed";
    let target: &mut dyn Write = if failed && !json_wanted { err } else { out };
    if target.write_all(text.as_bytes()).is_err() || target.flush().is_err() {
        return EXIT_REFUSED;
    }
    code
}

#[cfg(test)]
mod tests {
    use super::*;

    fn arguments(args: &[&str]) -> Vec<String> {
        args.iter().map(|item| (*item).to_owned()).collect()
    }

    #[test]
    fn the_token_is_withheld_as_written_and_as_json_escapes_it() {
        let token = "a\"b\\c";
        let json = serde_json::to_string(&json!({"m": format!("x {token} y")})).unwrap();
        assert!(!json.contains(token));
        let withheld = crate::withhold(&json, token);
        assert!(!withheld.contains("a\\\"b"), "{withheld}");
        assert!(withheld.contains(crate::WITHHELD));
        assert_eq!(
            crate::withhold(&format!("raw {token}"), token),
            format!("raw {}", crate::WITHHELD)
        );
        assert_eq!(crate::withhold("plain", "tok"), "plain");
    }

    #[test]
    fn text_input_is_bounded_and_requires_a_regular_file() {
        let directory = tempfile::tempdir().unwrap();
        assert!(read_post_text(directory.path()).is_err());
        let body = directory.path().join("body");
        std::fs::write(&body, "x".repeat(1024 * 1024)).unwrap();
        assert_eq!(read_post_text(&body).unwrap().len(), 1024 * 1024);
        #[cfg(unix)]
        {
            let link = directory.path().join("link");
            std::os::unix::fs::symlink(body, &link).unwrap();
            assert!(read_post_text(&link).is_err());
        }
        for flag in ["", "--confirm"] {
            let result = parse(&arguments(&["post", "--text-file", flag]));
            assert!(result.is_err());
        }
    }

    #[test]
    fn too_few_and_too_many_arguments_are_told_apart() {
        let few = parse(&arguments(&["read", "--config", "c"])).err().unwrap();
        assert!(few.message.contains("exactly one EVENT_ID"));
        let many = parse(&arguments(&["rooms", "extra", "--config", "c"]))
            .err()
            .unwrap();
        assert!(
            many.message
                .contains("more arguments than this command takes")
        );
    }

    #[test]
    fn every_flag_in_the_table_is_handled_for_its_command_and_no_other() {
        for command in commands::COMMANDS {
            for flag in command.flags {
                let mut given = vec![command.name, flag.name];
                if let Some(value) = flag.value {
                    given.push(match value {
                        "N" => "2048",
                        _ => "x",
                    });
                }
                if command.name == "read" {
                    given.push("event:1");
                }
                if command.name == "post"
                    && !["--text", "--text-file", "--file", "--retry", "--discard"]
                        .contains(&flag.name)
                {
                    given.extend(["--text", "x"]);
                }
                let parsed = parse(&arguments(&given));
                if let Err(error) = &parsed {
                    assert!(
                        !error.message.contains("not known")
                            && !error.message.contains("not handled"),
                        "{given:?}: {}",
                        error.message
                    );
                }
            }
            for other in commands::COMMANDS.iter().flat_map(|other| other.flags) {
                if command.flag(other.name).is_none() {
                    let refused = parse(&arguments(&[command.name, other.name]))
                        .err()
                        .expect("refused");
                    assert!(refused.message.contains("not known"), "{}", other.name);
                }
            }
        }
    }

    #[test]
    fn exit_statuses_follow_the_table() {
        let numbers: Vec<i32> = commands::EXIT_CODES.iter().map(|exit| exit.code).collect();
        assert_eq!(numbers, [0, 1, 2, 3, 4]);
        for (outcome, code, expected) in [
            ("failed", "usage", 2),
            ("failed", "rate_limited", 4),
            ("failed", "board_asked_to_wait", 4),
            ("failed", "read_failed", 1),
            ("refused", "id_conflict", 1),
            ("not_recorded", "x", 1),
            ("conflict", "id_conflict", 1),
            ("uncertain", "rate_limited", 3),
            ("preview", "", 0),
        ] {
            assert_eq!(
                status(&json!({"outcome": outcome, "code": code})),
                expected,
                "{outcome} {code}"
            );
        }
        assert_eq!(status(&json!({"command": "new"})), 0);
        for command in commands::COMMANDS {
            for code in command.exit_codes {
                assert!(numbers.contains(code));
            }
        }
        assert_eq!(not_dispatched().code, "not_dispatched");
    }
}
