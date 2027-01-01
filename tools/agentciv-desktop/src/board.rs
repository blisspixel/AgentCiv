//! No network activity until the visitor chooses a profile and checks its policy.
//! Each operation reopens the reviewed identity and rechecks discovery.
use crate::seen::Seen;
use agentciv_board::{
    backend::{Backend, BoardInfo, RoomOp, RoomOpResult},
    client::{ClientFile, load_client},
    forget,
    history::Request,
    http::Wire,
    http_commons::HttpCommons,
    notes::{self, Notes},
    pace::{Paced, Policy, READ, SYSTEM_CLOCK, WRITE},
    post::{self, DraftInput},
    profiles::{BoardProfile, Target},
    screen::{
        model::{BoardView, HostedRoomView},
        worker::describe,
    },
    session::Session,
    text::{clean_line, plain},
    time,
    town_square::{TownSquare, square_client},
    trust,
};
use serde_json::Value;
use std::path::Path;

pub type Result<T> = std::result::Result<T, &'static str>;
const CHANGED: &str = "The profile or policy changed. Review the server again.";
const UNKNOWN: &str = "Result unknown. Check the original receipt before posting again.";

#[derive(Clone, PartialEq, Debug)]
pub struct Identity {
    pub profile: BoardProfile,
    pub origin: String,
    pub world: String,
    pub account: String,
    pub credential: &'static str,
    pub members: Vec<String>,
}

fn client(profile: &BoardProfile) -> Result<ClientFile> {
    match &profile.target {
        Target::Demo => Ok(agentciv_board::demo::demo_client()),
        Target::Square(origin) => Ok(square_client(origin)),
        Target::ClientFile(path)
            if path.is_absolute()
                && !(cfg!(windows) && path.to_string_lossy().starts_with(r"\\")) =>
        {
            load_client(path).map_err(|_| "Can't read the local client file.")
        }
        _ => Err("Select a local profile with an absolute path."),
    }
}
impl Identity {
    pub fn review(profile: &BoardProfile) -> Result<Self> {
        Self::from(profile, &client(profile)?)
    }
    fn from(profile: &BoardProfile, c: &ClientFile) -> Result<Self> {
        if [&c.origin, &c.world, &c.principal]
            .into_iter()
            .chain(&c.members)
            .any(|v| {
                (!v.is_empty() && !clean_line(v, 1024))
                    || (!c.token.is_empty() && v.contains(&c.token))
            })
        {
            return Err("Check the profile fields.");
        }
        Ok(Self {
            profile: profile.clone(),
            origin: c.origin.clone(),
            world: c.world.clone(),
            account: c.principal.clone(),
            members: c.members.clone(),
            credential: match profile.target {
                Target::Demo => "None (offline demo)",
                Target::Square(_) => "Anonymous",
                _ if c.signing_key.is_some() => "Signing key",
                _ => "Bearer token",
            },
        })
    }
}

#[derive(Clone, PartialEq, Debug, Default)]
pub struct Terms {
    pub history: bool,
    pub commons_payload_bytes: Option<i64>,
    pub file_limit: Option<u64>,
    pub visibility: String,
    pub readers: String,
    pub minimum: Option<i64>,
    pub delay: Option<i64>,
    pub notices: Vec<String>,
    pub revision: Option<String>,
    pub writable: bool,
    pub oversight: Option<agentciv_board::backend::OversightNoticeInfo>,
    pub ending: Option<agentciv_board::backend::EndingPlanInfo>,
    pub charter: Option<agentciv_board::backend::CharterPointerInfo>,
    pub rooms_v1: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Preview {
    pub input: DraftInput,
    pub id: String,
    pub code: String,
    pub view: Value,
}
#[derive(Clone, PartialEq, Debug)]
pub enum RoomAction {
    Create {
        name: String,
        description: Option<String>,
        history_visibility: String,
    },
    Join(String),
    Decline(String),
    Leave(String),
    Rename {
        room_id: String,
        name: String,
    },
    Invite {
        room_id: String,
        principal: String,
    },
    Archive(String),
}

#[derive(Clone, PartialEq, Debug)]
pub enum NotesAction {
    Load,
    Add {
        kind: String,
        text: String,
        not_for_outside: bool,
    },
    SavePost {
        event_id: String,
        author: String,
        timestamp: String,
        text: String,
        not_for_outside: bool,
    },
    ToggleNoteOutside {
        id: String,
        mark: bool,
    },
    TogglePostOutside {
        event_id: String,
        mark: bool,
    },
    SetOutward {
        id: String,
        text: Option<String>,
    },
    Remove(String),
    ExportPlain(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct ForgetFileView {
    pub path: String,
    pub bytes: u64,
    pub what: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ForgetView {
    pub board_name: String,
    pub origin: String,
    pub world: String,
    pub principal: String,
    pub files: Vec<ForgetFileView>,
    pub screen_section: Option<String>,
    pub pending_uncertain: bool,
    pub kept: Vec<String>,
    pub code: String,
}

pub enum Action {
    File(crate::files::Request),
    Mark(Vec<agentciv_board::marks::Mark>),
    Drafts,
    Save(DraftInput),
    Resume(String),
    Discard(String),
    Notes(NotesAction),
    ForgetPreview,
    ForgetConfirm(String),
    WatchHandle { handle: String, add: bool },
    Check,
    Read,
    WatchOnce(i64),
    Event(String),
    History(Request),
    Room(RoomAction),
    Preview(DraftInput),
    Confirm(Box<Preview>, String),
}
pub enum Update {
    File(crate::files::Reply),
    Drafts(Vec<agentciv_board::drafts::Summary>, bool),
    Edit(DraftInput),
    Saved,
    Notes {
        notes: Box<Notes>,
        notice: String,
    },
    ForgetPlan(Box<ForgetView>),
    Forgotten(String),
    Watched {
        handles: Vec<String>,
        notice: String,
    },
    Policy(Box<Terms>),
    Board(Box<BoardView>, Seen, bool),
    Event(Result<Value>),
    WatchStopped(&'static str),
    RoomUpdated(String, Box<BoardView>, Seen),
    Marked(String),
    Review(Preview),
    Outcome(String),
}

pub fn load_notes(root: &Path, id: &Identity) -> Result<Notes> {
    if matches!(id.profile.target, Target::Demo | Target::Square(_)) {
        return Err("Local notes are kept only for private boards.");
    }
    let c = client(&id.profile)?;
    if Identity::from(&id.profile, &c)? != *id {
        return Err(CHANGED);
    }
    Notes::load(root, &c).map_err(|err| notes_error(err.code))
}

pub fn load_watched(root: &Path) -> Vec<String> {
    trust::watched(root).unwrap_or_default()
}

pub fn set_watched(root: &Path, handle: &str, add: bool) -> Result<Vec<String>> {
    trust::set_watch(root, handle, add).map_err(|err| match err.code {
        "invalid_handle" => "Enter one plain handle (up to 24 characters) to watch.",
        "too_many_watched" => "At most 32 handles can be watched on this device.",
        _ => "Could not save watched handles on this device.",
    })
}

fn notes_error(code: &str) -> &'static str {
    match code {
        "invalid_kind" => {
            "Others' claims can only be saved from a post on the board so the source is kept."
        }
        "empty_text" => "Write something before saving a note.",
        "invalid_text" => "The text has control or invisible characters or exceeds 8192 bytes.",
        "credential_in_text" => "Remove the credential before saving locally.",
        "text_unavailable" => "This post has no usable text to keep locally.",
        "not_your_words" => "Outward wording can only be approved for your own notes.",
        "not_found" => "No matching note or post was found.",
        "too_many_notes" => "Local notes limit reached on this device.",
        "too_many_marked" => "Too many posts are marked not for outside on this device.",
        "output_exists" => "A file already exists at that path. Choose a new path.",
        "notes_unusable" => "The local notes file is not usable and was left untouched.",
        _ => "Could not complete the local notes action.",
    }
}

fn forget_preview_value(root: &Path, id: &Identity, c: &ClientFile) -> Result<ForgetView> {
    let config = match &id.profile.target {
        Target::ClientFile(path) => Some(path.as_path()),
        _ => None,
    };
    let val = forget::command(root, c, Some(&id.profile.name), config, None)
        .map_err(|_| "Could not inspect local files for this board.")?;
    let files = val["local_files"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|item| ForgetFileView {
            path: item["path"].as_str().unwrap_or_default().to_owned(),
            bytes: item["bytes"].as_u64().unwrap_or(0),
            what: item["what"].as_str().unwrap_or_default().to_owned(),
        })
        .collect();
    let kept = val["kept"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|v| v.as_str().map(str::to_owned))
        .collect();
    Ok(ForgetView {
        board_name: id.profile.name.clone(),
        origin: id.origin.clone(),
        world: id.world.clone(),
        principal: id.account.clone(),
        files,
        screen_section: val["screen_section"].as_str().map(str::to_owned),
        pending_uncertain: val["pending_uncertain"] == true,
        kept,
        code: val["confirm"].as_str().unwrap_or_default().to_owned(),
    })
}

fn run_notes(root: &Path, c: &ClientFile, action: NotesAction, now: i64) -> Result<Update> {
    let mut store = Notes::load(root, c).map_err(|err| notes_error(err.code))?;
    let stamp = time::rfc3339(now).unwrap_or_default();
    let mut save_after = true;
    let notice = match action {
        NotesAction::Load => {
            save_after = false;
            String::new()
        }
        NotesAction::Add {
            kind,
            text,
            not_for_outside,
        } => {
            let id = store
                .add_personal(Some(&kind), &text, &stamp, not_for_outside, &c.token)
                .map_err(|err| notes_error(err.code))?;
            format!("Kept {id} on this device. Nothing was sent.")
        }
        NotesAction::SavePost {
            event_id,
            author,
            timestamp,
            text,
            not_for_outside,
        } => {
            let (id, stored_kind) = store
                .save_observed(
                    &c.principal,
                    &event_id,
                    &author,
                    &timestamp,
                    &text,
                    &stamp,
                    not_for_outside,
                    &c.token,
                )
                .map_err(|err| notes_error(err.code))?;
            format!(
                "Kept {id} locally as {}. Nothing was sent.",
                notes::label(stored_kind)
            )
        }
        NotesAction::ToggleNoteOutside { id, mark } => {
            store
                .set_note_outside(&id, mark)
                .map_err(|err| notes_error(err.code))?;
            if mark {
                "Marked note not for outside on this device. Nothing was sent.".to_owned()
            } else {
                "Unmarked note on this device. Nothing was sent.".to_owned()
            }
        }
        NotesAction::TogglePostOutside { event_id, mark } => {
            store
                .set_post_outside(&event_id, mark)
                .map_err(|err| notes_error(err.code))?;
            if mark {
                "Marked post not for outside on this device. This changes nothing on the board."
                    .to_owned()
            } else {
                "Removed local not-for-outside mark on this device.".to_owned()
            }
        }
        NotesAction::SetOutward { id, text } => {
            let clean = text
                .as_deref()
                .map(str::trim)
                .filter(|t| !t.is_empty())
                .map(str::to_owned);
            store
                .approve_outward(&id, clean.as_deref(), &c.token)
                .map_err(|err| notes_error(err.code))?;
            if clean.is_some() {
                "Approved outward wording saved locally. Exports will carry only that wording."
                    .to_owned()
            } else {
                "Cleared approved outward wording locally.".to_owned()
            }
        }
        NotesAction::Remove(id) => {
            store
                .remove_note(&id)
                .map_err(|err| notes_error(err.code))?;
            "Removed note from this device. Nothing was sent.".to_owned()
        }
        NotesAction::ExportPlain(path) => {
            save_after = false;
            let trimmed = path.trim();
            if trimmed.is_empty() {
                return Err("Enter a new file path before exporting local notes.");
            }
            let (exported, left_out) = notes::export_plain_file(&store, Path::new(trimmed))
                .map_err(|err| notes_error(err.code))?;
            format!(
                "Wrote {exported} note(s) to {trimmed}. {left_out} marked note(s) without outward wording left out cleanly. Nothing was sent."
            )
        }
    };
    if save_after {
        store.save().map_err(|err| notes_error(err.code))?;
    }
    Ok(Update::Notes {
        notes: Box::new(store),
        notice,
    })
}

pub fn open_demo() -> Result<(Identity, Terms, Box<BoardView>, Seen)> {
    let profile = BoardProfile::built_in_demo();
    let mut s = agentciv_board::demo::open_session();
    let info = s.info().map_err(|_| "Cannot open offline demo board.")?;
    let _ = s.sync().map_err(|e| e.code)?;
    let id = Identity::from(&profile, &s.client)?;
    let terms = policy(&info, None, false);
    let mut seen = Seen::load(&s.state, s.state.posts.values(), true, false);
    let mut view = describe(&profile, &s, Some(&info));
    decorate_posts(&mut view, &mut seen);
    Ok((id, terms, Box::new(view), seen))
}

pub fn preview_demo(input: DraftInput) -> Result<Preview> {
    let mut s = agentciv_board::demo::synced_session().map_err(|_| "Cannot open demo.")?;
    validate_demo_input(&s, &input)?;
    let draft = post::build_draft(&s, &input).map_err(|e| e.code)?;
    let r = post::preview(&mut s, &draft).map_err(|e| e.code)?;
    Ok(Preview {
        input,
        view: r["draft"].clone(),
        id: r["message_id"].as_str().ok_or(CHANGED)?.into(),
        code: r["confirm"].as_str().ok_or(CHANGED)?.into(),
    })
}

fn validate_demo_input(s: &Session<'_>, input: &DraftInput) -> Result<()> {
    if input.room_id.is_some() {
        return Err(CHANGED);
    }
    if let Some(parent) = &input.re {
        let post = s.state.posts.get(parent).ok_or(CHANGED)?;
        let mut audience = post.audience();
        let mut readers = input.to.clone();
        audience.sort();
        audience.dedup();
        readers.sort();
        readers.dedup();
        if !post.is_message()
            || post.text.is_none()
            || audience != readers
            || input.everyone
            || !readers.contains(&s.client.principal)
            || post.topic != input.room
            || post.room_id.is_some()
        {
            return Err(CHANGED);
        }
    }
    if input.everyone
        || (input.re.is_none()
            && (!input.to.contains(&s.client.principal)
                || input.to.iter().any(|reader| {
                    reader != &s.client.principal && !s.client.members.contains(reader)
                })))
    {
        return Err(CHANGED);
    }
    Ok(())
}

fn decorate_posts(view: &mut BoardView, seen: &mut Seen) {
    let names: std::collections::BTreeMap<String, String> = view
        .hosted_rooms
        .iter()
        .map(|room| (room.room_id.clone(), room.name.clone()))
        .collect();
    for post in &mut view.posts {
        seen.apply(post);
        if post.area_kind == "room_id"
            && let Some(room_id) = &post.room_id
            && let Some(name) = names.get(room_id)
        {
            post.area_label = name.clone();
        } else if let Some(topic) = &post.room
            && !matches!(post.area_kind.as_str(), "room" | "room_id")
        {
            post.area_label = format!("{} / {}", post.area_label, topic);
        }
    }
}

pub fn run(
    root: &Path,
    identity: &Identity,
    expected: Option<&Terms>,
    action: Action,
    wire: &dyn Wire,
) -> Result<Update> {
    if matches!(identity.profile.target, Target::Demo) {
        return match action {
            Action::Check => open_demo().map(|(_, terms, _, _)| Update::Policy(Box::new(terms))),
            Action::Read => open_demo().map(|(_, _, view, seen)| Update::Board(view, seen, false)),
            Action::Preview(input) => preview_demo(input).map(Update::Review),
            Action::Confirm(previous, typed) if !typed.is_empty() && previous.code == typed => {
                let _ = preview_demo(previous.input)?;
                Ok(Update::Outcome(
                    "Offline demo check finished locally. Nothing was sent and no real server recorded it."
                        .into(),
                ))
            }
            _ => Err("Offline demo runs locally without saved drafts, files, or network actions."),
        };
    }
    let c = client(&identity.profile)?;
    if Identity::from(&identity.profile, &c)? != *identity {
        return Err(CHANGED);
    }
    let now = time::now();
    let name = Some(identity.profile.name.clone());
    let public = matches!(identity.profile.target, Target::Square(_));
    match action {
        Action::WatchHandle { handle, add } => {
            let handles = set_watched(root, &handle, add)?;
            let notice = if add {
                "Added handle watch locally. Nothing was sent.".to_owned()
            } else {
                "Removed handle watch locally. Nothing was sent.".to_owned()
            };
            return Ok(Update::Watched { handles, notice });
        }
        Action::ForgetPreview => {
            return forget_preview_value(root, identity, &c)
                .map(|plan| Update::ForgetPlan(Box::new(plan)));
        }
        Action::ForgetConfirm(typed) => {
            let config = match &identity.profile.target {
                Target::ClientFile(path) => Some(path.as_path()),
                _ => None,
            };
            let result = forget::command(root, &c, name.as_deref(), config, Some(typed.trim()))
                .map_err(|err| {
                    if err.code == "preview_invalid" {
                        "Confirmation code did not match local files. Preview Leave and forget again."
                    } else {
                        "Could not remove one or more local files on this device."
                    }
                })?;
            let msg = result["message"]
                .as_str()
                .map_or_else(|| forget::FORGET_NOTICE.to_owned(), str::to_owned);
            return Ok(Update::Forgotten(msg));
        }
        Action::Notes(notes_action) => {
            if public {
                return Err("Local notes are kept only for private boards.");
            }
            return run_notes(root, &c, notes_action, now);
        }
        _ => {}
    }
    let paced = Paced::with(wire, &SYSTEM_CLOCK, Policy::NO_WAIT);
    let backend: Box<dyn Backend> = match &identity.profile.target {
        Target::Square(origin) => Box::new(TownSquare::paced(origin, paced, now)),
        _ => Box::new(HttpCommons::paced(c.clone(), name.clone(), paced).single_attempt()),
    };
    let mut s = Session::open_at(c, name, root, backend, now)
        .map_err(|_| "Cannot open the local board state.")?;
    s.state.ephemeral = public;
    if let Action::Mark(marks) = &action {
        if public || expected.is_none() {
            return Err(CHANGED);
        }
        agentciv_board::marks::remember(&s.state, marks)
            .map_err(|_| "Could not save local marks. Reopen the board to check.")?;
        return Ok(Update::Marked(marks[0].conversation().into()));
    }
    if !public && expected.is_some() {
        use agentciv_board::drafts;
        let local = |s: &Session| {
            Ok(Update::Drafts(
                drafts::list_with_file_labels(s, expected.is_some_and(|t| t.file_limit.is_some()))
                    .map_err(|e| e.code)?,
                s.state
                    .pending
                    .as_ref()
                    .is_some_and(|p| p.status != "draft"),
            ))
        };
        match &action {
            Action::Drafts => return local(&s),
            Action::Save(input) => {
                drafts::save(&mut s, input).map_err(|e| e.code)?;
                return Ok(Update::Saved);
            }
            Action::Resume(key) => {
                return drafts::edit(&mut s, key)
                    .map(Update::Edit)
                    .map_err(|e| e.code);
            }
            Action::Discard(key) => {
                drafts::discard(&mut s, key).map_err(|e| e.code)?;
                return local(&s);
            }
            _ => {}
        }
    }
    let file_action = matches!(action, Action::File(_));
    let event_action = matches!(action, Action::Event(_));
    let unavailable = |message| {
        if file_action {
            Ok(Update::File(crate::files::Reply::Failed(message)))
        } else if event_action {
            Ok(Update::Event(Err(message)))
        } else {
            Err(message)
        }
    };
    if s.waiting(READ).is_some() {
        return unavailable("The server asked this reader to wait. Try later.");
    }
    let sending = matches!(action, Action::Confirm(..) | Action::Room(_));
    let result = (|| {
        let Ok(info) = s.info() else {
            return unavailable("Policy unavailable. Check the server and connection.");
        };
        let mut terms = policy(&info, s.backend.terms_revision(), public);
        for line in &mut terms.notices {
            *line = s.scrub(line);
        }
        if matches!(action, Action::Check) {
            return Ok(Update::Policy(Box::new(terms)));
        }
        if expected != Some(&terms) {
            return Err(CHANGED);
        }
        perform(&mut s, identity, &info, terms.writable, action)
    })();
    if s.settle_pacing().is_err() {
        return unavailable(if sending {
            UNKNOWN
        } else if file_action {
            "Check the file outcome. Unable to save the local wait interval."
        } else {
            "Unable to save the local wait interval."
        });
    }
    result
}

fn policy(info: &BoardInfo, revision: Option<&str>, public: bool) -> Terms {
    Terms {
        history: info.history,
        commons_payload_bytes: if info.kind == agentciv_board::profiles::KIND_HTTP_COMMONS {
            info.max_payload_bytes
        } else {
            None
        },
        file_limit: info.file_limit,
        readers: info.who_can_read.to_owned(),
        visibility: plain(&info.visibility, false),
        minimum: info.retention_seconds,
        delay: info.expiry_max_delay_seconds,
        notices: info
            .board_notices
            .iter()
            .map(|(k, v)| format!("{k}  {}", plain(v, true)))
            .collect(),
        revision: revision.map(str::to_owned),
        writable: !public
            && info.visibility == "addressed"
            && info.capabilities.writes_open
            && info.capabilities.addressed_notes,
        oversight: info.oversight.clone(),
        ending: info.ending.clone(),
        charter: info.charter.clone(),
        rooms_v1: info.capabilities.persistent_rooms,
    }
}

fn load_board_view(
    s: &mut Session,
    id: &Identity,
    info: &BoardInfo,
    history_req: Option<Request>,
) -> Result<(Box<BoardView>, Seen)> {
    let mut seen = Seen::default();
    let mut view = if let Some(request) = history_req {
        let unrestricted = matches!(request.direction.as_str(), "newest" | "oldest")
            && request.from.is_none()
            && request.through.is_none();
        let window = s.history(request).map_err(|e| match e.code {
            "history_position" => {
                "No saved page in that direction. Choose Open board for recent messages."
            }
            "history_expired" => "Saved page expired. Open the board again to choose a new range.",
            _ => "Could not read this history page. Check the account and policy.",
        })?;
        if !s.state.ephemeral {
            let complete = unrestricted && window.earlier.is_none() && window.later.is_none();
            seen = Seen::load(&s.state, window.posts.iter(), complete, false);
        }
        agentciv_board::screen::worker::describe_history(&id.profile, s, info, window)
    } else {
        let result = s.sync().map_err(|e| e.code)?;
        if !s.state.ephemeral {
            seen = Seen::load(
                &s.state,
                s.state.posts.values(),
                true,
                result["history_gap_possible"] == true,
            );
        }
        describe(&id.profile, s, Some(info))
    };
    if info.capabilities.persistent_rooms && !s.state.ephemeral {
        let hosted = s.backend.list_rooms().map_err(|e| e.code)?;
        view.hosted_rooms = hosted
            .into_iter()
            .map(HostedRoomView::from_descriptor)
            .collect();
    }
    if !s.state.ephemeral {
        decorate_posts(&mut view, &mut seen);
    }
    Ok((Box::new(view), seen))
}

fn perform(
    s: &mut Session,
    id: &Identity,
    info: &BoardInfo,
    writable: bool,
    action: Action,
) -> Result<Update> {
    if let Action::File(request) = action {
        if s.state.ephemeral
            || info.file_limit.is_none()
            || (!writable && matches!(&request, crate::files::Request::Prepare(_)))
        {
            return Err(CHANGED);
        }
        if matches!(&request, crate::files::Request::Command(_, verb, _) if verb == "upload")
            && (!writable || s.waiting(WRITE).is_some())
        {
            return Ok(Update::File(crate::files::Reply::Failed(
                "Writing unavailable. Check the policy or wait.",
            )));
        }
        return Ok(Update::File(crate::files::run(s, request)));
    }
    if let Action::Event(event_id) = action {
        if s.state.ephemeral {
            return Err(CHANGED);
        }
        return Ok(Update::Event(s.event_result(&event_id).map_err(
            |e| match e.code {
                "window_unavailable" => {
                    "This server does not offer exact lookup. Go back to browse manually."
                }
                "invalid_event_id" => "Enter one exact, printable event ID up to 256 bytes.",
                "event_unavailable" => "Event unavailable in this view.",
                _ => "Could not verify this event. Check access and any server wait.",
            },
        )));
    }
    // Only a deliberate action waits. Recheck support after discovery. A hint
    // never supplies a cursor, a delivery result, a mark or any displayed text.
    if let Action::WatchOnce(after) = action {
        if s.state.ephemeral || !s.backend.watch_available() {
            return Ok(Update::WatchStopped("Watch unavailable. Refresh manually."));
        }
        match s.backend.watch_once(after) {
            Ok(true) => {}
            Ok(false) => {
                return Ok(Update::WatchStopped(
                    "No change hint. Refresh manually to check.",
                ));
            }
            Err(_) => {
                return Ok(Update::WatchStopped(
                    "Watch failed. Respect any server wait before refreshing.",
                ));
            }
        }
    }
    if matches!(
        action,
        Action::Read | Action::WatchOnce(_) | Action::History(_)
    ) {
        let history_req = match action {
            Action::History(q) => {
                if !info.history {
                    return Err(CHANGED);
                }
                Some(q)
            }
            _ if info.history => Some(Request::first("newest", "", "")),
            _ => None,
        };
        let (view, seen) = load_board_view(s, id, info, history_req)?;
        return Ok(Update::Board(
            view,
            seen,
            !s.state.ephemeral && s.backend.watch_available(),
        ));
    }
    if let Action::Room(room_op) = action {
        if s.state.ephemeral || !info.capabilities.persistent_rooms {
            return Err(CHANGED);
        }
        if s.waiting(WRITE).is_some() {
            return Err("The board asked this writer to wait. Try later.");
        }
        let borrowed = match &room_op {
            RoomAction::Create {
                name,
                description,
                history_visibility,
            } => RoomOp::Create {
                name: name.as_str(),
                description: description.as_deref(),
                history_visibility: Some(history_visibility.as_str()),
            },
            RoomAction::Join(room_id) => RoomOp::Join {
                room_id: room_id.as_str(),
            },
            RoomAction::Decline(room_id) => RoomOp::Decline {
                room_id: room_id.as_str(),
            },
            RoomAction::Leave(room_id) => RoomOp::Leave {
                room_id: room_id.as_str(),
            },
            RoomAction::Rename { room_id, name } => RoomOp::Rename {
                room_id: room_id.as_str(),
                name: name.as_str(),
            },
            RoomAction::Invite { room_id, principal } => RoomOp::Invite {
                room_id: room_id.as_str(),
                target_principal: principal.as_str(),
            },
            RoomAction::Archive(room_id) => RoomOp::Archive {
                room_id: room_id.as_str(),
            },
        };
        let status = match s.backend.room_operation(borrowed).map_err(|e| e.code)? {
            RoomOpResult::Room(room) => format!(
                "Room {} ({}) updated.",
                plain(&room.name, false),
                room.room_id
            ),
            RoomOpResult::Declined { room_id } => format!("Declined invitation to {room_id}."),
            RoomOpResult::Left { room_id } => format!("Left persistent room {room_id}."),
        };
        let history_req = if info.history {
            Some(Request::first("newest", "", ""))
        } else {
            None
        };
        let (view, seen) = load_board_view(s, id, info, history_req)?;
        return Ok(Update::RoomUpdated(status, view, seen));
    }
    if !writable {
        return Err("Reading only on this board.");
    }
    if s.state
        .pending
        .as_ref()
        .is_some_and(|p| p.status != "draft")
    {
        return Err(UNKNOWN);
    }
    let (input, review) = match action {
        Action::Preview(input) => (input, None),
        Action::Confirm(previous, typed) if !typed.is_empty() && previous.code == typed => {
            (previous.input.clone(), Some(previous))
        }
        _ => return Err("Check the confirmation code."),
    };
    if let Some(parent) = &input.re {
        let page;
        let post = if info.history {
            page = s
                .history(Request::first("resume", "", ""))
                .map_err(|_| CHANGED)?;
            page.posts
                .iter()
                .find(|p| &p.event_id == parent)
                .ok_or(CHANGED)?
        } else {
            s.sync().map_err(|e| e.code)?;
            s.state.posts.get(parent).ok_or(CHANGED)?
        };
        let mut audience = post.audience();
        let mut readers = input.to.clone();
        audience.sort();
        audience.dedup();
        readers.sort();
        readers.dedup();
        if !post.is_message()
            || post.text.is_none()
            || audience != readers
            || input.everyone
            || !readers.contains(&s.client.principal)
            || post.topic != input.room
            || post.room_id != input.room_id
        {
            return Err(CHANGED);
        }
    }
    let draft = if input.room_id.is_some() {
        if input.everyone {
            return Err(CHANGED);
        }
        post::resolve_room_draft(s, &input).map_err(|e| e.code)?
    } else {
        if input.everyone
            || (input.re.is_none()
                && (!input.to.contains(&s.client.principal)
                    || input.to.iter().any(|reader| {
                        reader != &s.client.principal && !s.client.members.contains(reader)
                    })))
        {
            return Err(CHANGED);
        }
        post::build_draft(s, &input).map_err(|e| e.code)?
    };
    if let Some(previous) = review {
        if s.waiting(WRITE).is_some() {
            return Err("Wait before sending.");
        }
        let saved = s.state.pending.as_ref().ok_or(CHANGED)?;
        if saved.id != previous.id || saved.view != previous.view || saved.code != previous.code {
            return Err(CHANGED);
        }
        let result = post::confirm(s, &draft, &previous.code).map_err(|err| {
            if s.state
                .pending
                .as_ref()
                .is_some_and(|p| p.status == "draft")
            {
                err.code
            } else {
                UNKNOWN
            }
        })?;
        let status = match result["outcome"].as_str() {
            Some("recorded") => {
                let event = s.scrub(&plain(
                    result["event_id"].as_str().unwrap_or("an event"),
                    false,
                ));
                if info.file_limit.is_some()
                    && agentciv_board::attachments::Offer::parse(&input.text).is_some()
                {
                    format!(
                        "File description recorded as {event}. No file uploaded. Refresh the board and open File options on your message to review the upload."
                    )
                } else {
                    format!("Recorded on board as {event}.")
                }
            }
            Some("not_recorded" | "refused") => "Not recorded. Review the draft again.".to_owned(),
            _ => return Err(UNKNOWN),
        };
        return Ok(Update::Outcome(status));
    }
    let r = post::review_again(s, &draft).map_err(|e| e.code)?;
    Ok(Update::Review(Preview {
        input,
        view: r["draft"].clone(),
        id: r["message_id"].as_str().ok_or(CHANGED)?.into(),
        code: r["confirm"].as_str().ok_or(CHANGED)?.into(),
    }))
}
