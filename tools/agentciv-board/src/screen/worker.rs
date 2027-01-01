//! The board thread. It owns every board's session and its state file, reads the boards on
//! a visible interval while the screen is open, and carries out what the screen asks:
//! marking posts read or unread, and the same preview, confirm, retry and discard steps
//! the line face uses (`post.rs`, unchanged). It stops when the screen quits; nothing is
//! read in the background afterwards.

use super::model::{
    BoardKind, BoardView, ConnectionFacts, Event, HostedRoomView, LinkView, Posting, ViewPost,
};
use crate::backend::{BoardInfo, RoomOp, RoomOpResult};
use crate::client::load_client;
use crate::http::Wire;
use crate::http_commons::HttpCommons;
use crate::pace::{READ, WRITE};
use crate::post::{DraftInput, confirm, discard, resolve_room_draft, retry, review_again};
use crate::profiles::{BoardProfile, Target};
use crate::session::{Session, connection};
use crate::state::Post;
use crate::text::{plain, shorten};
use crate::town_square::{POSTING_CLOSED, TownSquare, square_client};
use crate::{BoardError, refuse};
use serde_json::Value;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

/// The shortest time between two reads of one board that the visitor asks for by hand.
/// A board asked again sooner is not read again; what this client holds stays shown.
pub const MANUAL_REFRESH_GAP: Duration = Duration::from_secs(5);

/// Owned room operation values passed from the UI thread to the worker thread.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum RoomOpOwned {
    Create {
        name: String,
        description: Option<String>,
        history_visibility: Option<String>,
    },
    Invite {
        room_id: String,
        target_principal: String,
    },
    Decline {
        room_id: String,
    },
    Leave {
        room_id: String,
    },
    Join {
        room_id: String,
    },
    Rename {
        room_id: String,
        name: String,
    },
    Archive {
        room_id: String,
    },
}

/// What the screen asks the board thread to do.
#[derive(Clone, Debug, PartialEq)]
pub enum Command {
    /// Read every board now, except one already read by hand in the last
    /// [`MANUAL_REFRESH_GAP`].
    Poll,
    File {
        board: String,
        args: Vec<String>,
    },
    EventWindow {
        board: String,
        request: u64,
        id: String,
    },
    History {
        board: String,
        args: Vec<String>,
    },
    /// Mark posts read (or unread again), locally.
    Mark {
        board: String,
        ids: Vec<String>,
        read: bool,
    },
    Preview {
        board: String,
        input: DraftInput,
    },
    Confirm {
        board: String,
        input: DraftInput,
        code: String,
    },
    Retry {
        board: String,
    },
    Discard {
        board: String,
    },
    RoomOp {
        board: String,
        op: RoomOpOwned,
    },
    /// Show the local notes of a board, read from this device only.
    Notes {
        board: String,
    },
    /// Preview what forgetting a board would remove from this device.
    Forget {
        board: String,
    },
    Quit,
}

struct Entry<'w> {
    profile: BoardProfile,
    session: Option<Session<'w>>,
    open_error: Option<BoardError>,
    rebuild: String,
    read_denial: Option<&'static str>,
}

/// Every board the screen shows, with its session.
pub struct Boards<'w> {
    wire: &'w dyn Wire,
    directory: PathBuf,
    entries: Vec<Entry<'w>>,
    /// When each board was last read because the visitor asked, for the throttle.
    refreshed: HashMap<String, Instant>,
    watch: bool,
}

pub fn kind_of(profile: &BoardProfile) -> BoardKind {
    match profile.target {
        Target::Square(_) => BoardKind::Public,
        Target::ClientFile(_) | Target::Demo => BoardKind::Private,
    }
}

fn error_pair(error: &BoardError) -> (String, String) {
    (error.code.to_owned(), error.message.clone())
}

impl<'w> Boards<'w> {
    pub fn open(
        profiles: Vec<BoardProfile>,
        directory: &Path,
        wire: &'w dyn Wire,
        now: i64,
    ) -> Self {
        let mut boards = Self {
            wire,
            directory: directory.to_owned(),
            entries: Vec::new(),
            refreshed: HashMap::new(),
            watch: false,
        };
        for profile in profiles {
            let mut entry = Entry {
                profile,
                session: None,
                open_error: None,
                rebuild: String::new(),
                read_denial: None,
            };
            boards.reopen(&mut entry, now);
            boards.entries.push(entry);
        }
        boards
    }

    /// One optional hint per idle interval. Never fan out across profiles.
    pub fn with_watch(mut self, enabled: bool) -> Self {
        self.watch = enabled && self.entries.len() == 1;
        self
    }

    fn wakeup(&mut self, now: i64) -> bool {
        let Some(session) = self.entries[0].session.as_mut() else {
            return false;
        };
        session.now = now;
        if !session.backend.watch_available() || session.waiting(READ).is_some() {
            return false;
        }
        let after = session
            .state
            .posts
            .values()
            .map(|p| p.sequence)
            .max()
            .unwrap_or(0);
        let changed = session.backend.watch_once(after);
        // A 429 on the optional read still binds later reads and restarts.
        session.settle_pacing().is_ok() && matches!(changed, Ok(true))
    }

    /// The screen never sits out a wait on its board thread: a refusal is shown, and the
    /// next read comes on the screen's own interval.
    fn paced(&self) -> crate::pace::Paced<'w> {
        crate::pace::Paced::with(
            self.wire,
            &crate::pace::SYSTEM_CLOCK,
            crate::pace::Policy::NO_WAIT,
        )
    }

    fn backend(
        &self,
        profile: &BoardProfile,
        session: &Session<'w>,
        now: i64,
    ) -> Box<dyn crate::backend::Backend + 'w> {
        match &profile.target {
            Target::Square(origin) => Box::new(TownSquare::paced(origin, self.paced(), now)),
            Target::Demo => Box::new(crate::demo::DemoBackend::new()),
            Target::ClientFile(_) => Box::new(HttpCommons::paced(
                session.client.clone(),
                Some(profile.name.clone()),
                self.paced(),
            )),
        }
    }

    fn reopen(&self, entry: &mut Entry<'w>, now: i64) {
        let opened = match &entry.profile.target {
            Target::Square(origin) => {
                let client = square_client(origin);
                Session::open_at(
                    client,
                    Some(entry.profile.name.clone()),
                    &self.directory,
                    Box::new(TownSquare::paced(origin, self.paced(), now)),
                    now,
                )
                .and_then(|mut session| {
                    // As in the line face: no Town Square text is kept on disk.
                    session.state.ephemeral = true;
                    if !session.state.posts.is_empty() || session.state.cursor.is_some() {
                        session.state.save()?;
                    }
                    Ok(session)
                })
            }
            Target::Demo => Ok(crate::demo::open_session()),
            Target::ClientFile(path) => load_client(path).and_then(|client| {
                let backend = HttpCommons::paced(
                    client.clone(),
                    Some(entry.profile.name.clone()),
                    self.paced(),
                );
                Session::open_at(
                    client,
                    Some(entry.profile.name.clone()),
                    &self.directory,
                    Box::new(backend),
                    now,
                )
            }),
        };
        match opened {
            Ok(session) => {
                entry.session = Some(session);
                entry.open_error = None;
            }
            Err(error) => {
                entry.session = None;
                entry.open_error = Some(error);
            }
        }
    }

    pub fn names(&self) -> Vec<(String, BoardKind)> {
        self.entries
            .iter()
            .map(|entry| (entry.profile.name.clone(), kind_of(&entry.profile)))
            .collect()
    }

    fn index(&self, board: &str) -> Option<usize> {
        self.entries
            .iter()
            .position(|entry| entry.profile.name == board)
    }

    /// Read one board and describe it. A board that cannot be reached still shows what this
    /// client holds, with the reason.
    pub fn poll_one(&mut self, index: usize, now: i64) -> BoardView {
        let mut entry = std::mem::replace(
            &mut self.entries[index],
            Entry {
                profile: BoardProfile::built_in_square(),
                session: None,
                open_error: None,
                rebuild: String::new(),
                read_denial: None,
            },
        );
        if entry.session.is_none() {
            self.reopen(&mut entry, now);
        }
        let mut view = match entry.session.as_mut() {
            None => {
                let mut view = BoardView::waiting(&entry.profile.name, kind_of(&entry.profile));
                view.error = entry.open_error.as_ref().map(error_pair);
                view.polled_at = Some(now);
                view
            }
            Some(session) => {
                // A fresh backend for every read: fresh discovery and fresh connection facts.
                session.backend = self.backend(&entry.profile, session, now);
                session.now = now;
                // While a wait the board asked for lasts, nothing is sent: what this
                // client holds is shown with the board's request, as the line face does.
                if let Some(refusal) = session.waiting(READ) {
                    let mut view = describe(&entry.profile, session, None);
                    view.error = Some(error_pair(&refusal));
                    view.polled_at = Some(now);
                    view
                } else {
                    let info = session.info();
                    let mut synced = match &info {
                        Ok(_) => session.sync().map(|report| {
                            if report["history_gap_possible"] == true {
                                entry.rebuild = rebuild_report(session, &report);
                            }
                        }),
                        Err(error) => Err(error.clone()),
                    };
                    let hosted_rooms = if let Ok(info_val) = &info
                        && info_val.capabilities.persistent_rooms
                        && !matches!(
                            synced.as_ref().err().map(|e| e.code),
                            Some("authentication_required" | "forbidden")
                        ) {
                        match session.backend.list_rooms() {
                            Ok(rooms) => rooms
                                .into_iter()
                                .map(HostedRoomView::from_descriptor)
                                .collect(),
                            Err(err) => {
                                if synced.is_ok()
                                    || matches!(err.code, "authentication_required" | "forbidden")
                                {
                                    synced = Err(err);
                                }
                                Vec::new()
                            }
                        }
                    } else {
                        Vec::new()
                    };
                    // Keep a wait this read stopped on, so the next read honours it.
                    let settled = session.settle_pacing().map(|_| ());
                    let mut view = describe(&entry.profile, session, info.as_ref().ok());
                    view.hosted_rooms = hosted_rooms;
                    view.error = synced.and(settled).err().as_ref().map(error_pair);
                    view.polled_at = Some(now);
                    view
                }
            }
        };
        view.rebuild.clone_from(&entry.rebuild);
        // An unreachable host after a refusal has not restored read access.
        // Hold this board's screen closed until a complete successful poll.
        if let Some(code) = view.read_denial() {
            entry.read_denial = Some(code);
        } else if view.loaded && view.error.is_none() {
            entry.read_denial = None;
        }
        if let Some(code) = entry.read_denial {
            view.withhold(code);
            entry.rebuild.clone_from(&view.rebuild);
        }
        if view.error.is_none()
            && view.profile_binding.is_some()
            && view.other_records > 0
            && let Some(session) = &entry.session
        {
            view.notices = recent_notices(session);
        }
        self.entries[index] = entry;
        view
    }

    pub fn poll(&mut self, now: i64) -> Vec<BoardView> {
        (0..self.entries.len())
            .map(|index| self.poll_one(index, now))
            .collect()
    }

    /// A read the visitor asked for: every board not already read by hand in the last
    /// [`MANUAL_REFRESH_GAP`]. A board skipped here keeps the view it has.
    pub fn refresh(&mut self, now: i64) -> Vec<BoardView> {
        let mut views = Vec::new();
        for index in 0..self.entries.len() {
            let name = self.entries[index].profile.name.clone();
            if self
                .refreshed
                .get(&name)
                .is_some_and(|at| at.elapsed() < MANUAL_REFRESH_GAP)
            {
                continue;
            }
            self.refreshed.insert(name, Instant::now());
            views.push(self.poll_one(index, now));
        }
        views
    }

    /// Carry out one command. Returns the events to send back to the screen.
    pub fn handle(&mut self, command: Command, now: i64) -> Vec<Event> {
        match command {
            Command::Poll => self
                .refresh(now)
                .into_iter()
                .map(|view| Event::Board(Box::new(view)))
                .collect(),
            Command::Quit => Vec::new(),
            Command::Notes { board } | Command::Forget { board }
                if self.index(&board).is_none() =>
            {
                vec![Event::History {
                    board,
                    text: "That board is not open here.".to_owned(),
                }]
            }
            Command::Notes { board } => {
                let index = self.index(&board).expect("checked board");
                // A note can include a quotation from the old view.
                if self.entries[index].read_denial.is_some() {
                    return vec![Event::History {
                        board,
                        text: super::model::READ_DENIED.into(),
                    }];
                }
                let text = match self.entries[index].session.as_ref() {
                    Some(session)
                        if !matches!(self.entries[index].profile.target, Target::Square(_)) =>
                    {
                        match crate::notes::command(session, &crate::notes::Request::default()) {
                            Ok(value) => crate::render::render(&value),
                            Err(error) => error.message,
                        }
                    }
                    _ => "Notes are kept for configured private boards.".to_owned(),
                };
                vec![Event::History {
                    board,
                    text: format!(
                        "{text}\nUse agentciv-board notes --board {} to add, save, mark or export.",
                        plain(&self.entries[index].profile.name, false)
                    ),
                }]
            }
            Command::Forget { board } => {
                let index = self.index(&board).expect("checked board");
                let entry = &self.entries[index];
                let text = match (entry.session.as_ref(), &entry.profile.target) {
                    (Some(session), Target::ClientFile(path)) => crate::forget::command(
                        &self.directory,
                        &session.client,
                        Some(&entry.profile.name),
                        Some(path),
                        None,
                    ),
                    (Some(session), Target::Square(_)) => crate::forget::command(
                        &self.directory,
                        &session.client,
                        Some(&entry.profile.name),
                        None,
                        None,
                    ),
                    _ => Err(refuse(
                        "board_unavailable",
                        "That board could not be opened, so nothing can be previewed.",
                    )),
                }
                .map_or_else(|error| error.message, |value| crate::render::render(&value));
                vec![Event::History {
                    board,
                    text: format!(
                        "{text}\nThe screen keeps this board's state open, so nothing is removed \
                         from here. Leave the screen, then run the line command shown to remove \
                         these copies."
                    ),
                }]
            }
            Command::Mark { board, ids, read } => {
                let Some(session) = self
                    .index(&board)
                    .and_then(|index| self.entries[index].session.as_mut())
                else {
                    return vec![Event::MarkSaved(false)];
                };
                let before = session.state.read.clone();
                for id in ids {
                    if read {
                        session.state.read.insert(id);
                    } else {
                        session.state.read.remove(&id);
                    }
                }
                let saved = session.state.save().is_ok();
                if !saved {
                    session.state.read = before;
                }
                vec![Event::MarkSaved(saved)]
            }
            Command::File { board, args } => {
                let sends = if args.first().is_some_and(|a| a == "upload") {
                    Sends::Post
                } else {
                    Sends::Reads
                };
                let result = self.posting(&board, now, sends, |session| {
                    if let [op, path] = args.as_slice()
                        && op == "offer"
                    {
                        return crate::attachments::offer(session, std::path::Path::new(path))
                            .map(|file| Value::String(file.text()));
                    }
                    crate::attachments::command(session, &args)
                });
                let text = match result {
                    Ok(Value::String(text)) => return vec![Event::Offered { board, text }],
                    Ok(value) => crate::attachments::summary(&value),
                    Err((_, message)) => message,
                };
                vec![Event::History {
                    board,
                    text: format!("File action\n{text}"),
                }]
            }
            Command::EventWindow { board, request, id } => {
                // Recheck the board's advertised route and policy for each explicit lookup.
                if let Some(index) = self.index(&board)
                    && let Some(session) = &self.entries[index].session
                {
                    let backend = self.backend(&self.entries[index].profile, session, now);
                    if let Some(session) = &mut self.entries[index].session {
                        session.backend = backend;
                    }
                }
                let text = match self.posting(&board, now, Sends::Reads, |session| {
                    session.event_result(&id)
                }) {
                    Ok(page) => crate::render::render(&page),
                    Err((_, message)) => message,
                };
                vec![Event::EventWindow {
                    board,
                    request,
                    text,
                }]
            }
            Command::History { board, args } => {
                let result = self.posting(&board, now, Sends::Reads, |session| {
                    session.history_result(&args)
                });
                let text = match result {
                    Ok(page) => crate::render::render(&page),
                    Err((_, message)) => message,
                };
                vec![Event::History { board, text }]
            }
            Command::Preview { board, input } => {
                let result = self.posting(&board, now, Sends::Reads, |session| {
                    let draft = resolve_room_draft(session, &input)?;
                    if session
                        .state
                        .pending
                        .as_ref()
                        .is_some_and(|p| p.status == "uncertain")
                    {
                        crate::post::preview(session, &draft)
                    } else {
                        review_again(session, &draft)
                    }
                });
                vec![Event::Previewed { board, result }]
            }
            Command::Confirm { board, input, code } => {
                let result = self.posting(&board, now, Sends::Post, |session| {
                    let draft = resolve_room_draft(session, &input)?;
                    confirm(session, &draft, &code)
                });
                self.after_post(board, result, now)
            }
            Command::Retry { board } => {
                let result = self.posting(&board, now, Sends::Post, retry);
                self.after_post(board, result, now)
            }
            Command::Discard { board } => {
                let result = self.posting(&board, now, Sends::Local, discard);
                vec![Event::Posted { board, result }]
            }
            Command::RoomOp { board, op } => {
                let result = self.posting(&board, now, Sends::Post, |session| {
                    let borrowed = match &op {
                        RoomOpOwned::Create {
                            name,
                            description,
                            history_visibility,
                        } => RoomOp::Create {
                            name,
                            description: description.as_deref(),
                            history_visibility: history_visibility.as_deref(),
                        },
                        RoomOpOwned::Invite {
                            room_id,
                            target_principal,
                        } => RoomOp::Invite {
                            room_id,
                            target_principal,
                        },
                        RoomOpOwned::Decline { room_id } => RoomOp::Decline { room_id },
                        RoomOpOwned::Leave { room_id } => RoomOp::Leave { room_id },
                        RoomOpOwned::Join { room_id } => RoomOp::Join { room_id },
                        RoomOpOwned::Rename { room_id, name } => RoomOp::Rename { room_id, name },
                        RoomOpOwned::Archive { room_id } => RoomOp::Archive { room_id },
                    };
                    let msg = match session.backend.room_operation(borrowed)? {
                        RoomOpResult::Room(room) => {
                            format!("Room {} ({}) updated.", room.name, room.room_id)
                        }
                        RoomOpResult::Declined { room_id } => {
                            format!("Declined invitation to {room_id}.")
                        }
                        RoomOpResult::Left { room_id } => {
                            format!("Left room {room_id}.")
                        }
                    };
                    Ok(serde_json::json!({ "message": msg }))
                });
                let msg = result.map(|val| {
                    val["message"]
                        .as_str()
                        .unwrap_or("Room updated.")
                        .to_owned()
                });
                let mut events = vec![Event::RoomDone {
                    board: board.clone(),
                    result: msg,
                }];
                if let Some(index) = self.index(&board) {
                    events.push(Event::Board(Box::new(self.poll_one(index, now))));
                }
                events
            }
        }
    }

    fn after_post(
        &mut self,
        board: String,
        result: Result<Value, (String, String)>,
        now: i64,
    ) -> Vec<Event> {
        let recorded = result
            .as_ref()
            .is_ok_and(|value| value["outcome"] == "recorded");
        let mut events = vec![Event::Posted {
            board: board.clone(),
            result,
        }];
        if recorded && let Some(index) = self.index(&board) {
            events.push(Event::Board(Box::new(self.poll_one(index, now))));
        }
        events
    }

    fn posting(
        &mut self,
        board: &str,
        now: i64,
        sends: Sends,
        work: impl FnOnce(&mut Session<'w>) -> crate::Result<Value>,
    ) -> Result<Value, (String, String)> {
        let index = self.index(board).ok_or_else(|| {
            (
                "board_not_found".to_owned(),
                "That board is not open here.".to_owned(),
            )
        })?;
        if matches!(self.entries[index].profile.target, Target::Square(_)) {
            return Err(error_pair(&refuse("posting_unavailable", POSTING_CLOSED)));
        }
        if !matches!(sends, Sends::Local)
            && let Some(code) = self.entries[index].read_denial
        {
            return Err((code.into(), super::model::READ_DENIED.into()));
        }
        let session = self.entries[index].session.as_mut().ok_or_else(|| {
            (
                "board_unavailable".to_owned(),
                "That board could not be opened. Nothing was sent.".to_owned(),
            )
        })?;
        session.now = now;
        // The same holds as the line face: a read hold stops every step that contacts the
        // board, a write hold stops sending a post. Nothing is sent while one lasts.
        let held = match sends {
            Sends::Local => None,
            Sends::Reads => session.waiting(READ),
            Sends::Post => session.waiting(READ).or_else(|| session.waiting(WRITE)),
        };
        if let Some(refusal) = held {
            return Err(error_pair(&refusal));
        }
        let token = session.client.token.clone();
        let outcome = work(session);
        // Keep any wait the board asked for in this step, so later steps honour it.
        let settled = session.settle_pacing();
        let outcome = match (outcome, settled) {
            (Ok(value), Err(error)) if value["outcome"] != "recorded" => Err(error),
            (outcome, _) => outcome,
        };
        outcome
            .map(|value| {
                let text = value.to_string();
                if token.is_empty() || !text.contains(&token) {
                    return value;
                }
                serde_json::from_str(&crate::withhold(&text, &token)).unwrap_or(Value::Null)
            })
            .map_err(|error| error_pair(&error))
    }
}

/// What a posting step may send, for the pacing holds it must honour.
#[derive(Clone, Copy)]
enum Sends {
    /// Nothing leaves this client (discarding a pending post).
    Local,
    /// Reads only (a preview fetches discovery and the view).
    Reads,
    /// A post (confirm, retry).
    Post,
}

fn author_warnings(key: &Value) -> Vec<String> {
    let names = |value: &Value| {
        value
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect::<Vec<_>>()
            .join(", ")
    };
    let mut lines = Vec::new();
    if key["handle_within_contract"] != true {
        lines.push("! this handle is outside the board's handle rules".to_owned());
    }
    if key["display_tag_matches_key"] != true {
        lines.push(
            "! the fingerprint in the board's display tag does not match this key".to_owned(),
        );
    }
    if key["changed_key"] == true {
        lines.push(format!(
            "! this handle was seen before under another key ({}); this is a different key",
            names(&key["same_handle_other_keys"])
        ));
    } else if key["same_handle_other_keys"]
        .as_array()
        .is_some_and(|items| !items.is_empty())
    {
        lines.push(format!(
            "! another key uses this same handle: {}",
            names(&key["same_handle_other_keys"])
        ));
    }
    for other in key["looks_like"].as_array().into_iter().flatten() {
        lines.push(format!(
            "! looks like \"{}\" ({}), a different key",
            other["handle"].as_str().unwrap_or_default(),
            other["fingerprint"].as_str().unwrap_or_default()
        ));
    }
    let others = names(&key["other_handles_for_this_key"]);
    if !others.is_empty() {
        lines.push(format!(
            "! this key also arrived with other handles: {others}"
        ));
    }
    lines
}

fn shown_time(timestamp: &str) -> String {
    let bytes = timestamp.as_bytes();
    if bytes.len() >= 16
        && bytes[..16].is_ascii()
        && bytes[10] == b'T'
        && bytes[13] == b':'
        && timestamp.ends_with('Z')
    {
        format!("{} {}Z", &timestamp[5..10], &timestamp[11..16])
    } else {
        shorten(timestamp, 32)
    }
}

/// One post as the screen shows it, from the same safe entry the line face prints.
pub fn view_post(session: &Session, post: &Post) -> ViewPost {
    view_post_in(session, post, &session.state.posts)
}

/// Same as [`view_post`], comparing repeated text across `posts` (such as a history window).
pub fn view_post_in(
    session: &Session,
    post: &Post,
    posts: &std::collections::BTreeMap<String, Post>,
) -> ViewPost {
    let entry = session.entry_in(post, posts);
    let listing = session.conversation(post);
    let scrub = |text: &str| session.scrub(text);
    let line = |value: &Value| scrub(value.as_str().unwrap_or_default());
    let key = entry
        .get("author_key")
        .filter(|key| key.is_object())
        .cloned();
    let author = match &key {
        Some(key) => format!(
            "{} \"{}\" (unverified)",
            key["fingerprint"].as_str().unwrap_or("fp:unknown"),
            key["handle"].as_str().unwrap_or_default()
        ),
        None => line(&entry["author"]),
    };
    let reply_to_me = post.re.as_deref().is_some_and(|parent| {
        session
            .state
            .posts
            .get(parent)
            .is_some_and(|found| found.author == session.client.principal)
    }) && post.author != session.client.principal;
    let cleaning = entry.get("text_cleaning").map(|cleaning| {
        let count = |name: &str| cleaning[name].as_u64().unwrap_or(0);
        format!(
            "[cleaned: {} escape sequences and {} control characters removed; {} bidi, {} \
             zero-width and {} other hidden characters shown as escapes]",
            count("escape_sequences_removed"),
            count("control_characters_removed"),
            count("bidi_controls_shown"),
            count("zero_width_characters_shown"),
            count("other_hidden_characters_shown")
        )
    });
    let links = entry["links"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|link| LinkView {
            shown: line(&link["shown"]),
            host_ascii: link["host_ascii"].as_str().map(scrub),
            international: link["international"] == true,
        })
        .collect();
    use super::model::ExactText;
    let text = scrub(entry["text"].as_str().unwrap_or_default());
    // Transport and older saved posts may have already replaced a credential.
    // A literal copy of the placeholder is ambiguous. Do not claim exactness.
    let unchanged =
        |field: &String| !field.contains(crate::WITHHELD) && scrub(&plain(field, false)) == *field;
    let exact = match post.text.as_ref() {
        Some(raw)
            if key.is_none()
                && !session.state.ephemeral
                && cleaning.is_none()
                && post.withheld.is_none()
                && unchanged(&post.event_id)
                && unchanged(&post.author)
                && post.to.iter().chain(&post.topic).all(unchanged)
                && !raw.contains(crate::WITHHELD)
                && !raw.is_empty() =>
        {
            if raw == &text {
                ExactText::Shown
            } else if raw.contains('\t') && raw.replace('\t', "    ") == text && scrub(raw) == *raw
            {
                ExactText::WithTabs(raw.clone())
            } else {
                ExactText::Unavailable
            }
        }
        _ => ExactText::Unavailable,
    };
    ViewPost {
        id: post.event_id.clone(),
        exact,
        shown_id: line(&entry["event_id"]),
        timestamp: line(&entry["timestamp"]),
        sequence: post.sequence,
        area: listing.key,
        area_kind: listing.kind.to_owned(),
        area_label: scrub(&plain(&listing.label, false)),
        author,
        author_id: post
            .author_key_id
            .clone()
            .unwrap_or_else(|| plain(&post.author, false)),
        principal: key.is_none().then(|| plain(&post.author, false)),
        time: shown_time(&line(&entry["timestamp"])),
        text,
        own: entry["own"] == true,
        unread: session.unread(post),
        reply_to_me,
        parent: post.re.clone(),
        parent_visible: entry["parent"]["visible"] == true,
        to: entry["to"]
            .as_array()
            .into_iter()
            .flatten()
            .map(line)
            .collect(),
        room: entry["room"].as_str().map(scrub),
        room_id: post.room_id.clone(),
        expires_in: entry["expires_in"].as_str().map(scrub),
        warnings: key
            .as_ref()
            .map(author_warnings)
            .unwrap_or_default()
            .into_iter()
            .chain(
                crate::trust::shown_messages(&entry)
                    .into_iter()
                    .map(|message| format!("! {}", scrub(&message))),
            )
            .collect(),
        links,
        key,
        withheld: entry["text_withheld"].as_str().map(scrub),
        cleaning,
    }
}

/// A board as the screen shows it: facts from discovery when it was reached, and the posts
/// held, whether or not this read reached it.
pub fn describe_history(
    profile: &BoardProfile,
    session: &Session,
    info: &BoardInfo,
    window: crate::history::Window,
) -> BoardView {
    let mut combined = session.state.posts.clone();
    for post in &window.posts {
        combined.insert(post.event_id.clone(), post.clone());
    }
    let mut view = describe_metadata(profile, session, Some(info));
    view.other_records = window.posts.iter().filter(|p| !p.is_message()).count();
    view.posts = window
        .posts
        .iter()
        .filter(|p| p.is_message())
        .map(|p| view_post_in(session, p, &combined))
        .collect();
    view.history = Some(crate::history::Position {
        earlier: window.earlier.is_some(),
        later: window.later.is_some(),
        notice: window.notice,
        reverse: window.reverse,
    });
    view
}

fn describe_metadata(
    profile: &BoardProfile,
    session: &Session,
    info: Option<&BoardInfo>,
) -> BoardView {
    let mut view = BoardView::waiting(&profile.name, kind_of(profile));
    view.fictional_demo = profile.target == Target::Demo;
    view.loaded = info.is_some();
    view.principal = plain(&session.client.principal, false);
    if view.kind == BoardKind::Private && !view.fictional_demo {
        view.profile_binding = Some(crate::state::identity_tag(&session.client));
    }
    view.roster = session
        .client
        .members
        .iter()
        .map(|member| plain(member, false))
        .collect();
    if let Some(info) = info {
        view.activities = info.activities.clone();
        view.file_limit = info.file_limit;
        view.title = shorten(&plain(&info.title, false), 48);
        view.retention_seconds = info.retention_seconds;
        view.expiry_max_delay_seconds = info.expiry_max_delay_seconds;
        view.max_bytes = info.max_payload_bytes;
        view.connection = Some(ConnectionFacts::from_json(&connection(info)));
        view.addressed = info.capabilities.addressed_notes;
        view.rooms_v1 = info.capabilities.persistent_rooms;
        view.who_can_read = info.who_can_read.to_owned();
        view.oversight = info.oversight.clone();
        view.ending = info.ending.clone();
        view.charter = info.charter.clone();
    }
    if view.kind == BoardKind::Public {
        view.posting = Posting::Closed(POSTING_CLOSED.to_owned());
        view.addressed = false;
    }
    view
}

// Bound bytes as well as screen columns, including strings of combining marks.
// The fields passed here are already single-line display strings.
fn report_field(session: &Session, text: &str) -> String {
    let shown = session.scrub(text);
    if shown.len() > 256 {
        format!("{}...", &shown[..shown.floor_char_boundary(256)])
    } else {
        shown
    }
}

fn rebuild_report(session: &Session, report: &Value) -> String {
    let reason = report["resync_reason"].as_str().unwrap_or("unknown");
    let mut lines = vec![
        format!("Latest reread: {reason}"),
        "Some history may be missing. Check the source before quoting.".into(),
    ];
    if let Some(seq) = report["expired_through_sequence"].as_i64() {
        lines.push(format!(
            "Deletion through world sequence {seq}. This position cannot tell you how many posts you missed."
        ));
    }
    for (label, count, ids) in [
        ("Changed records", "changed_count", "changed_event_ids"),
        ("Local copies dropped", "dropped_count", "dropped_event_ids"),
    ] {
        lines.push(format!("{label}: {} (up to 20 IDs)", report[count]));
        if let Some(items) = report[ids].as_array() {
            for id in items.iter().filter_map(Value::as_str).take(20) {
                lines.push(format!("  | {}", report_field(session, id)));
            }
        }
    }
    lines.join("\n")
}

fn recent_notices(session: &Session) -> String {
    let (items, older) = session.notice_page(None);
    let mut lines = vec!["Recent notices (latest 20)".to_owned()];
    for item in items {
        let field = |name: &str| report_field(session, item[name].as_str().unwrap_or_default());
        lines.push(format!(
            "  | {} {} by {} ({})",
            item["sequence"],
            field("kind"),
            field("author"),
            field("event_id")
        ));
    }
    if let Some(seq) = older {
        lines.push(format!(
            "Earlier notices in the line client for this board:\nrooms --before-notice {seq}"
        ));
    }
    lines.join("\n")
}

pub fn describe(profile: &BoardProfile, session: &Session, info: Option<&BoardInfo>) -> BoardView {
    let mut view = describe_metadata(profile, session, info);
    let ordered = session.ordered();
    view.other_records = ordered.iter().filter(|post| !post.is_message()).count();
    view.posts = ordered
        .iter()
        .filter(|post| post.is_message())
        .map(|post| view_post(session, post))
        .collect();
    view
}

/// The board thread's loop: read every board, then wait for commands until the interval
/// has passed, and again. It ends when the screen quits or goes away.
pub fn serve(
    mut boards: Boards,
    commands: &Receiver<Command>,
    events: &Sender<Event>,
    interval: Duration,
    clock: &dyn Fn() -> i64,
) {
    loop {
        let mut watch = boards.watch;
        // An unavailable later board must not hold back an earlier result.
        for index in 0..boards.entries.len() {
            let view = boards.poll_one(index, clock());
            watch &= view.error.is_none();
            if events.send(Event::Board(Box::new(view))).is_err() {
                return;
            }
        }
        let started = Instant::now();
        loop {
            let deadline = if watch { interval / 2 } else { interval };
            let left = deadline.saturating_sub(started.elapsed());
            if !watch && left.is_zero() {
                break;
            }
            match commands.recv_timeout(left) {
                Ok(Command::Quit) | Err(RecvTimeoutError::Disconnected) => return,
                Ok(command) => {
                    // A command can replace the session or change its basis.
                    watch = false;
                    for event in boards.handle(command, clock()) {
                        if events.send(event).is_err() {
                            return;
                        }
                    }
                }
                Err(RecvTimeoutError::Timeout) if watch => {
                    watch = false;
                    if boards.wakeup(clock()) {
                        // Begin the next ordinary poll now, with fresh discovery
                        // and the saved cursor. No sequence comes from the hint.
                        break;
                    }
                }
                Err(RecvTimeoutError::Timeout) => break,
            }
        }
    }
}
