//! The screen's state and its one update function. `update` takes the state and one event
//! and returns the new state with the effects to carry out (commands for the board thread,
//! saving the local screen file, the external editor, quitting). It draws nothing and
//! touches no terminal or network, so tests drive it directly.

use super::editor::Editor;
use super::keymap::{ACTIONS, ARGUMENT_COMMANDS, Action, Key, KeyMap, fuzzy};
use super::store::{MAX_HIGHLIGHTS, MAX_LIST, SavedDraft, Store};
use super::theme::{ColorMode, MONOCHROME_THEME, TERMINAL_THEME, Theme};
use super::worker::{Command, RoomOpOwned};
use crate::post::DraftInput;
use crate::text::{plain, shorten};
use serde_json::Value;
use std::cell::Cell;
use std::collections::BTreeSet;

pub(super) const READ_DENIED: &str = "Read access denied. Refresh after access returns.";

/// Public boards are readable by anyone; private boards need a credential.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BoardKind {
    Public,
    Private,
}

/// What this client observed about the last connection to a board.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct ConnectionFacts {
    /// `post_quantum_hybrid`, `classical`, `plain_http_loopback` or `not_observed`.
    pub word: String,
    pub protocol: Option<String>,
    pub group: Option<String>,
    /// How this client authenticates here: `token`, `key ALG fp:...`, or none.
    pub credential: Option<String>,
    /// True when the key is not offered by the board or its registration is ending.
    pub credential_warning: bool,
}

impl ConnectionFacts {
    pub fn from_json(value: &Value) -> Self {
        let text = |key: &str| {
            value[key]
                .as_str()
                .map(|item| shorten(&plain(item, false), 32))
        };
        Self {
            word: value["key_exchange"]
                .as_str()
                .unwrap_or("not_observed")
                .to_owned(),
            protocol: text("tls_protocol"),
            group: text("key_exchange_group"),
            credential: Self::credential(&value["authentication"]),
            credential_warning: value["authentication"]["method"] == "signed_request"
                && (value["authentication"]["offered_by_board"] != true
                    || matches!(
                        value["authentication"]["key_expiry"].as_str(),
                        Some("expired" | "expires_soon")
                    )),
        }
    }

    fn credential(auth: &Value) -> Option<String> {
        let text = |key: &str| shorten(&plain(auth[key].as_str().unwrap_or("?"), false), 24);
        match auth["method"].as_str() {
            Some("bearer_token") => Some("token".to_owned()),
            Some("signed_request") => Some(format!("key {} {}", text("alg"), text("fingerprint"))),
            _ => None,
        }
    }

    /// The credential as the overview's sentence.
    pub fn credential_long(&self) -> Option<String> {
        let credential = self.credential.as_deref()?;
        Some(match credential {
            "token" => "bearer token (not shown)".to_owned(),
            key => {
                let mut line = format!("signed requests, {key}, no token sent");
                if self.credential_warning {
                    line.push_str("; see welcome");
                }
                line
            }
        })
    }

    /// A short form for the status bar. The second value is true for a warning.
    pub fn short(&self) -> (String, bool) {
        let tls = || {
            format!(
                "{} {}",
                self.protocol.as_deref().unwrap_or("TLS"),
                self.group.as_deref().unwrap_or("?")
            )
        };
        match self.word.as_str() {
            "post_quantum_hybrid" => (tls(), false),
            "classical" => (format!("! {} classical", tls()), true),
            "plain_http_loopback" => ("http loopback, no TLS".to_owned(), false),
            _ => ("TLS not observed".to_owned(), false),
        }
    }

    /// The full sentence, as the line face prints it.
    pub fn long(&self) -> String {
        let tls = || {
            format!(
                "{} {}",
                self.protocol.as_deref().unwrap_or("TLS"),
                self.group.as_deref().unwrap_or("?")
            )
        };
        match self.word.as_str() {
            "post_quantum_hybrid" => format!("{} (post-quantum hybrid key exchange)", tls()),
            "classical" => format!("{} (classical key exchange, not post-quantum)", tls()),
            "plain_http_loopback" => "plain http on a loopback address, no TLS".to_owned(),
            _ => "TLS details were not observed by this transport".to_owned(),
        }
    }
}

/// One link in a post. It is never fetched or opened.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct LinkView {
    pub shown: String,
    pub host_ascii: Option<String>,
    pub international: bool,
}

/// Text that can be carried over without silently changing the original.
/// The terminal shows spaces for tabs. Retain the original only in that case.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum ExactText {
    #[default]
    Unavailable,
    Shown,
    WithTabs(String),
}

impl ViewPost {
    pub fn exact_text(&self) -> Option<&str> {
        if self.withheld.is_some() || self.cleaning.is_some() || self.shown_id != self.id {
            return None;
        }
        match &self.exact {
            ExactText::Unavailable => None,
            ExactText::Shown => Some(&self.text),
            ExactText::WithTabs(original) => Some(original),
        }
    }
}

/// One post, already made safe to draw by the board thread.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ViewPost {
    /// The board's own id, used only as a key here; shown through `shown_id`.
    pub id: String,
    pub shown_id: String,
    pub exact: ExactText,
    pub timestamp: String,
    pub sequence: i64,
    /// The conversation it is listed under: key, kind and label.
    pub area: String,
    pub area_kind: String,
    pub area_label: String,
    /// Who wrote it, as shown: a key fingerprint and the unverified handle, or a principal.
    pub author: String,
    /// What a mute matches: the author key id, or the principal.
    pub author_id: String,
    /// The author's principal on a private board, for a private reply.
    pub principal: Option<String>,
    pub time: String,
    pub text: String,
    pub own: bool,
    pub unread: bool,
    pub reply_to_me: bool,
    pub parent: Option<String>,
    pub parent_visible: bool,
    pub to: Vec<String>,
    pub room: Option<String>,
    pub room_id: Option<String>,
    pub expires_in: Option<String>,
    pub warnings: Vec<String>,
    pub links: Vec<LinkView>,
    /// Key facts for the key info view (Town Square), as the line face reports them.
    pub key: Option<Value>,
    pub withheld: Option<String>,
    /// What the sanitizer changed, said plainly.
    pub cleaning: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Posting {
    Open,
    /// Posting is not available here, with the reason in plain words.
    Closed(String),
}

/// Hosted persistent room view derived from `rooms.v1`.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct HostedRoomView {
    pub room_id: String,
    pub name: String,
    pub description: Option<String>,
    pub history_visibility: String,
    pub archived: bool,
    pub members: Vec<(String, String)>,
    pub invited: Vec<(String, String)>,
    pub revision: u64,
}

impl HostedRoomView {
    pub fn from_descriptor(desc: crate::backend::HostedRoomDescriptor) -> Self {
        Self {
            room_id: desc.room_id,
            name: plain(&desc.name, false),
            description: desc.description.map(|d| plain(&d, false)),
            history_visibility: desc.history_visibility,
            archived: desc.archived,
            members: desc
                .members
                .into_iter()
                .map(|m| (plain(&m.principal, false), m.role))
                .collect(),
            invited: desc
                .invited
                .into_iter()
                .map(|i| (plain(&i.principal, false), plain(&i.invited_by, false)))
                .collect(),
            revision: desc.revision,
        }
    }

    pub fn role_of(&self, principal: &str) -> Option<&str> {
        self.members
            .iter()
            .find(|(p, _)| p == principal)
            .map(|(_, role)| role.as_str())
    }

    pub fn is_invited(&self, principal: &str) -> bool {
        self.invited.iter().any(|(p, _)| p == principal)
    }

    pub fn badge(&self, principal: &str) -> String {
        let mut tags = Vec::new();
        if let Some(role) = self.role_of(principal) {
            tags.push(role.to_owned());
        } else if self.is_invited(principal) {
            tags.push("INVITED".to_owned());
        }
        if self.archived {
            tags.push("archived".to_owned());
        }
        if tags.is_empty() {
            String::new()
        } else {
            format!(" [{}]", tags.join(", "))
        }
    }
}

/// One board as the screen shows it.
#[derive(Clone, Debug, PartialEq)]
pub struct BoardView {
    pub history: Option<crate::history::Position>,
    pub activities: Vec<crate::activities::Activity>,
    pub file_limit: Option<u64>,
    pub rooms_v1: bool,
    pub hosted_rooms: Vec<HostedRoomView>,
    pub name: String,
    pub kind: BoardKind,
    pub title: String,
    /// Who you are on this board.
    pub principal: String,
    pub roster: Vec<String>,
    pub retention_seconds: Option<i64>,
    pub expiry_max_delay_seconds: Option<i64>,
    pub max_bytes: Option<i64>,
    pub connection: Option<ConnectionFacts>,
    pub posting: Posting,
    pub addressed: bool,
    pub who_can_read: String,
    pub posts: Vec<ViewPost>,
    pub other_records: usize,
    /// Latest completed Commons rebuild and the current notice page, for this window only.
    pub rebuild: String,
    pub notices: String,
    /// The last read failed. A denied private read hides held posts.
    pub error: Option<(String, String)>,
    pub polled_at: Option<i64>,
    /// Last authenticated refresh that actually finished, distinct from an attempt.
    pub last_read_at: Option<i64>,
    pub profile_binding: Option<String>,
    pub oversight: Option<crate::backend::OversightNoticeInfo>,
    pub ending: Option<crate::backend::EndingPlanInfo>,
    pub charter: Option<crate::backend::CharterPointerInfo>,
    pub loaded: bool,
    pub fictional_demo: bool,
}

impl BoardView {
    pub fn waiting(name: &str, kind: BoardKind) -> Self {
        Self {
            history: None,
            activities: vec![],
            file_limit: None,
            rooms_v1: false,
            hosted_rooms: Vec::new(),
            name: name.to_owned(),
            kind,
            title: name.to_owned(),
            principal: String::new(),
            roster: Vec::new(),
            retention_seconds: None,
            expiry_max_delay_seconds: None,
            max_bytes: None,
            connection: None,
            posting: Posting::Open,
            addressed: kind == BoardKind::Private,
            who_can_read: String::new(),
            posts: Vec::new(),
            other_records: 0,
            rebuild: String::new(),
            notices: String::new(),
            error: None,
            polled_at: None,
            last_read_at: None,
            profile_binding: None,
            oversight: None,
            ending: None,
            charter: None,
            loaded: false,
            fictional_demo: false,
        }
    }

    pub(super) fn read_denial(&self) -> Option<&'static str> {
        let (code, _) = self.error.as_ref()?;
        match (self.kind, code.as_str()) {
            (BoardKind::Private, "authentication_required") => Some("authentication_required"),
            (BoardKind::Private, "forbidden") => Some("forbidden"),
            _ => None,
        }
    }

    /// Do not carry a prior disclosure, room name, event ID or excerpt into a
    /// refused view. Keep only the reason for a previously reported history gap.
    pub(super) fn withhold(&mut self, code: &str) {
        let mut hidden = Self::waiting(&self.name, self.kind);
        hidden.polled_at = self.polled_at;
        hidden.error = Some((code.into(), READ_DENIED.into()));
        hidden.posting = Posting::Closed(READ_DENIED.into());
        if let Some(reason @ ("Latest reread: cursor_expired" | "Latest reread: prefix_changed")) =
            self.rebuild.lines().next()
        {
            hidden.rebuild = format!("{reason}\nSome history may be missing.");
        }
        *self = hidden;
    }

    pub fn unread(&self) -> usize {
        self.posts.iter().filter(|post| post.unread).count()
    }

    pub fn last_read(&self) -> Option<i64> {
        if self.loaded && self.error.is_none() {
            self.polled_at.or(self.last_read_at)
        } else {
            self.last_read_at
        }
    }

    pub fn post(&self, id: &str) -> Option<&ViewPost> {
        self.posts.iter().find(|post| post.id == id)
    }

    pub fn hosted_room(&self, room_id: &str) -> Option<&HostedRoomView> {
        self.hosted_rooms
            .iter()
            .find(|room| room.room_id == room_id)
    }

    /// The header words: always the board kind in words, never colour alone.
    pub fn header(&self) -> String {
        if self.fictional_demo {
            return "FICTIONAL OFFLINE DEMO - no account - no network - nothing saved".to_owned();
        }
        match self.kind {
            BoardKind::Public => {
                let expiry = match self.retention_seconds {
                    Some(seconds) if seconds > 0 && seconds % 3600 == 0 => {
                        format!("posts expire after {}h", seconds / 3600)
                    }
                    Some(seconds) if seconds > 0 => format!("posts expire after {seconds}s"),
                    _ => "expiry not known yet".to_owned(),
                };
                format!(
                    "{} == PUBLIC == anyone can read == {expiry}",
                    self.title.to_uppercase()
                )
            }
            BoardKind::Private => format!(
                "{}{} - PRIVATE - operator can read - {}",
                self.name,
                if self.activities.is_empty() {
                    ""
                } else {
                    " :games"
                },
                self.history_label()
            ),
        }
    }

    pub fn history_label(&self) -> String {
        let words = retention_words(self.retention_seconds);
        match self.retention_seconds {
            Some(n) if n > 0 && self.expiry_max_delay_seconds.is_some() => {
                format!("expires after {}", words.trim_start_matches("kept "))
            }
            Some(n) if n > 0 => format!("{words} minimum"),
            _ => words,
        }
    }

    pub fn kind_word(&self) -> &'static str {
        if self.fictional_demo {
            return "DEMO";
        }
        match self.kind {
            BoardKind::Public => "PUBLIC",
            BoardKind::Private => "PRIVATE",
        }
    }
}

pub fn retention_words(seconds: Option<i64>) -> String {
    match seconds {
        Some(86_400) => "kept 1 day".to_owned(),
        Some(seconds) if seconds >= 86_400 && seconds % 86_400 == 0 => {
            format!("kept {} days", seconds / 86_400)
        }
        Some(3600) => "kept 1 hour".to_owned(),
        Some(seconds) if seconds > 0 && seconds % 3600 == 0 => {
            format!("kept {} hours", seconds / 3600)
        }
        Some(seconds) if seconds > 0 => format!("kept {seconds}s"),
        Some(0) => "no minimum from operator".to_owned(),
        _ => "retention not stated".to_owned(),
    }
}

/// One conversation in a board's view.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Area {
    pub key: String,
    pub kind: String,
    pub label: String,
    pub room_id: Option<String>,
    pub posts: usize,
    pub unread: usize,
    pub muted: usize,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Conversation {
    pub area: String,
    pub selected: Option<String>,
    /// The "new since" divider sits before this post.
    pub divider: Option<String>,
    /// Where `End` jumped from, so `Esc` returns there.
    pub back: Option<String>,
    /// Follow only this post's reply chain.
    pub thread: Option<String>,
    pub came_from: Box<View>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum View {
    Overview {
        selected: usize,
    },
    Areas {
        selected: usize,
    },
    Conversation(Conversation),
    Bookmarks {
        selected: usize,
    },
    Search {
        query: String,
        results: Vec<String>,
        selected: usize,
    },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Mode {
    Post,
    Reply,
    Private,
}

impl Mode {
    fn name(self) -> &'static str {
        match self {
            Self::Post => "post",
            Self::Reply => "reply",
            Self::Private => "private",
        }
    }

    fn parse(value: &str) -> Self {
        match value {
            "reply" => Self::Reply,
            "private" => Self::Private,
            _ => Self::Post,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Composer {
    pub board: String,
    pub area: String,
    pub mode: Mode,
    pub re: Option<String>,
    pub to: Vec<String>,
    pub everyone: bool,
    pub room: Option<String>,
    pub room_id: Option<String>,
    pub editor: Editor,
}

impl Composer {
    pub fn input(&self) -> DraftInput {
        DraftInput {
            text: self.editor.text(),
            to: self.to.clone(),
            everyone: self.everyone && self.to.is_empty(),
            room: self.room.clone(),
            room_id: self.room_id.clone(),
            re: self.re.clone(),
            if_unchanged: false,
        }
    }

    fn saved(&self) -> SavedDraft {
        SavedDraft {
            text: self.editor.text(),
            mode: self.mode.name().to_owned(),
            re: self.re.clone(),
            to: self.to.clone(),
            everyone: self.everyone && self.to.is_empty(),
            room: self.room.clone(),
            room_id: self.room_id.clone(),
        }
    }

    /// Who this goes to, in words.
    pub fn audience(&self) -> String {
        if self.everyone {
            "everyone on the roster".to_owned()
        } else {
            self.to
                .iter()
                .map(|item| plain(item, false))
                .collect::<Vec<_>>()
                .join(", ")
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Preview {
    pub composer: Composer,
    /// The preview from the board thread; `None` while it is being prepared.
    pub result: Option<Value>,
    pub error: Option<String>,
    pub code: String,
    /// Set once the typed code was sent, while the answer is awaited.
    pub sending: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Overlay {
    Drafts {
        text: String,
        scroll: usize,
    },
    EventWindow {
        board: String,
        request: u64,
        text: String,
        scroll: usize,
    },
    History {
        board: String,
        text: String,
        scroll: usize,
    },
    Personal(Box<super::personal::Form>),
    Question(usize),
    Help {
        scroll: usize,
    },
    Palette {
        input: String,
        selected: usize,
    },
    KeyInfo {
        post: String,
        scroll: usize,
    },
    Changes {
        scroll: usize,
    },
    Powers {
        scroll: usize,
    },
    Links {
        post: String,
        selected: usize,
        confirming: bool,
    },
    Themes {
        selected: usize,
    },
    Composer(Composer),
    Preview(Box<Preview>),
    Prompt {
        input: String,
    },
    Notice {
        title: String,
        lines: Vec<String>,
    },
}

/// Things `update` asks the runtime to do.
#[derive(Clone, Debug, PartialEq)]
pub enum Effect {
    Launch {
        binding: String,
        activity: crate::activities::Activity,
    },
    LocalProfile {
        save: bool,
    },
    Command(Command),
    SaveStore,
    /// Open the visitor's own `$EDITOR` on this text.
    ExternalEditor(String),
    /// Write this theme file into the themes folder.
    ExportTheme {
        name: String,
        text: String,
    },
    Quit,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    Offered {
        board: String,
        text: String,
    },
    EventWindow {
        board: String,
        request: u64,
        text: String,
    },
    History {
        board: String,
        text: String,
    },
    Key(Key),
    Paste(String),
    Resize(u16, u16),
    /// The clock, in Unix seconds.
    Tick(i64),
    Board(Box<BoardView>),
    RoomDone {
        board: String,
        result: Result<String, (String, String)>,
    },
    /// The worker finished a local read marker change, successfully or otherwise.
    MarkSaved(bool),
    Previewed {
        board: String,
        result: Result<Value, (String, String)>,
    },
    Posted {
        board: String,
        result: Result<Value, (String, String)>,
    },
    EditorDone(Result<String, String>),
}

pub struct App {
    pub boards: Vec<BoardView>,
    pub current: usize,
    pub view: View,
    pub overlay: Option<Overlay>,
    /// A late answer cannot replace another lookup after Esc, even on the same board.
    window_request: u64,
    pub keymap: KeyMap,
    pub themes: Vec<Theme>,
    /// The theme under the cursor in the theme chooser, shown before it is applied.
    pub previewing: Option<usize>,
    /// A theme chosen with `--theme` for this run only.
    pub forced_theme: Option<usize>,
    pub color: ColorMode,
    pub layout: u8,
    pub store: Store,
    pub store_dirty: bool,
    pub status: String,
    pub now: i64,
    pub poll_seconds: u64,
    pub skipped: BTreeSet<(String, String)>,
    pub undo: Option<(String, Vec<String>)>,
    pub show_muted: bool,
    pub reduced_motion: bool,
    pub size: (u16, u16),
    /// Where the conversation pane starts drawing, kept across draws so newer posts
    /// never move the reader.
    pub top: Cell<Option<String>>,
    /// The last drawn selection and how much of that post fits, in display rows.
    pub(crate) reading: Cell<Option<Reading>>,
    /// First visible preview row, final offset and page step, set by the last draw.
    pub(crate) review: Cell<(usize, usize, usize)>,
}

impl App {
    pub fn new(
        boards: Vec<BoardView>,
        keymap: KeyMap,
        themes: Vec<Theme>,
        mut store: Store,
    ) -> Self {
        for board in &boards {
            upgrade_replies(&mut store, board);
        }
        let layout = store.layout.filter(|n| (1..=3).contains(n)).unwrap_or(2);
        Self {
            boards,
            current: 0,
            view: View::Overview { selected: 0 },
            overlay: None,
            window_request: 0,
            keymap,
            themes,
            previewing: None,
            forced_theme: None,
            color: ColorMode::Ansi16,
            layout,
            store,
            store_dirty: false,
            status: String::new(),
            now: 0,
            poll_seconds: 60,
            skipped: BTreeSet::new(),
            undo: None,
            show_muted: false,
            reduced_motion: false,
            size: (80, 24),
            top: Cell::new(None),
            reading: Cell::new(None),
            review: Cell::default(),
        }
    }

    pub fn board(&self) -> Option<&BoardView> {
        self.boards.get(self.current)
    }

    pub fn board_name(&self) -> String {
        self.board()
            .map(|board| board.name.clone())
            .unwrap_or_default()
    }

    pub fn theme_named(&self, name: &str) -> Option<usize> {
        self.themes
            .iter()
            .position(|theme| theme.name == name && theme.refused.is_none())
    }

    /// The theme in use: the one being previewed, else this board's own, else the
    /// machine's choice, else monochrome without colour and the terminal palette with it.
    pub fn theme(&self) -> &Theme {
        let name = self
            .board()
            .map(|board| board.name.as_str())
            .unwrap_or_default();
        let chosen = self
            .previewing
            .filter(|index| self.themes[*index].refused.is_none())
            .or(self.forced_theme)
            .or_else(|| {
                self.store
                    .board_ref(name)
                    .and_then(|local| local.theme.as_deref())
                    .and_then(|theme| self.theme_named(theme))
            })
            .or_else(|| {
                self.store
                    .theme
                    .as_deref()
                    .and_then(|theme| self.theme_named(theme))
            })
            .or_else(|| {
                self.theme_named(if self.color == ColorMode::Mono {
                    MONOCHROME_THEME
                } else {
                    TERMINAL_THEME
                })
            })
            .unwrap_or(0);
        &self.themes[chosen]
    }

    pub fn muted(&self, board: &str) -> BTreeSet<String> {
        self.store
            .board_ref(board)
            .map(|local| local.muted.clone())
            .unwrap_or_default()
    }

    pub fn bookmarks(&self, board: &str) -> BTreeSet<String> {
        if self
            .boards
            .iter()
            .any(|b| b.name == board && b.read_denial().is_some())
        {
            return BTreeSet::new();
        }
        self.store
            .board_ref(board)
            .map(|local| local.bookmarks.clone())
            .unwrap_or_default()
    }

    /// True when the post mentions your own name or a highlighted word.
    pub fn highlighted(&self, board: &BoardView, post: &ViewPost) -> bool {
        let text = post.text.to_lowercase();
        let own = !board.principal.is_empty()
            && board.kind == BoardKind::Private
            && !post.own
            && text.contains(&board.principal.to_lowercase());
        own || self.store.board_ref(&board.name).is_some_and(|local| {
            local
                .highlights
                .iter()
                .any(|word| text.contains(&word.to_lowercase()))
        })
    }

    /// Conversations in a board, in order of first post.
    pub fn areas(&self, board: &BoardView) -> Vec<Area> {
        let muted = self.muted(&board.name);
        let mut areas: Vec<Area> = Vec::new();
        for post in &board.posts {
            let index = match areas.iter().position(|area| area.key == post.area) {
                Some(index) => index,
                None => {
                    areas.push(Area {
                        key: post.area.clone(),
                        kind: post.area_kind.clone(),
                        label: post.area_label.clone(),
                        room_id: post.room_id.clone(),
                        posts: 0,
                        unread: 0,
                        muted: 0,
                    });
                    areas.len() - 1
                }
            };
            let area = &mut areas[index];
            if muted.contains(&post.author_id) {
                area.muted += 1;
                continue;
            }
            area.posts += 1;
            area.unread += usize::from(post.unread);
        }
        if board.rooms_v1 {
            for hosted in &board.hosted_rooms {
                let key = format!("room_id:{}", hosted.room_id);
                if let Some(existing) = areas.iter_mut().find(|area| area.key == key) {
                    existing.label = hosted.name.clone();
                    existing.room_id = Some(hosted.room_id.clone());
                } else {
                    areas.push(Area {
                        key,
                        kind: "room_id".to_owned(),
                        label: hosted.name.clone(),
                        room_id: Some(hosted.room_id.clone()),
                        posts: 0,
                        unread: 0,
                        muted: 0,
                    });
                }
            }
        }
        areas
    }

    /// The posts a conversation view shows, in order.
    pub fn visible(&self, board: &BoardView, conversation: &Conversation) -> Vec<ViewPost> {
        let muted = self.muted(&board.name);
        let chain = conversation
            .thread
            .as_deref()
            .map(|root| thread_members(board, root));
        board
            .posts
            .iter()
            .filter(|post| match &chain {
                Some(chain) => chain.contains(&post.id),
                None => post.area == conversation.area,
            })
            .filter(|post| self.show_muted || !muted.contains(&post.author_id))
            .cloned()
            .collect()
    }

    pub fn hidden_muted(&self, board: &BoardView, conversation: &Conversation) -> usize {
        if self.show_muted {
            return 0;
        }
        let muted = self.muted(&board.name);
        board
            .posts
            .iter()
            .filter(|post| post.area == conversation.area && muted.contains(&post.author_id))
            .count()
    }

    fn selected_post(&self) -> Option<ViewPost> {
        let board = self.board()?;
        match &self.view {
            View::Conversation(conversation) => conversation
                .selected
                .as_deref()
                .and_then(|id| board.post(id))
                .cloned(),
            View::Search {
                results, selected, ..
            } => results
                .get(*selected)
                .and_then(|id| board.post(id))
                .cloned(),
            View::Bookmarks { selected } => self
                .bookmarks(&board.name)
                .iter()
                .nth(*selected)
                .and_then(|id| board.post(id))
                .cloned(),
            _ => None,
        }
    }
}

/// The root of a post's reply chain among held posts, and every post that descends from it.
pub fn thread_members(board: &BoardView, start: &str) -> BTreeSet<String> {
    let mut root = start.to_owned();
    let mut guard = 0;
    while let Some(parent) = board
        .post(&root)
        .and_then(|post| post.parent.clone())
        .filter(|parent| board.post(parent).is_some())
    {
        root = parent;
        guard += 1;
        if guard > board.posts.len() {
            break;
        }
    }
    let mut members = BTreeSet::from([root]);
    loop {
        let before = members.len();
        for post in &board.posts {
            if post
                .parent
                .as_ref()
                .is_some_and(|parent| members.contains(parent))
            {
                members.insert(post.id.clone());
            }
        }
        if members.len() == before {
            return members;
        }
    }
}

/// The pure update: one event in, the new state and its effects out.
pub fn update(mut app: App, event: Event) -> (App, Vec<Effect>) {
    let effects = step(&mut app, event);
    (app, effects)
}

/// The same update, in place.
pub fn step(app: &mut App, event: Event) -> Vec<Effect> {
    let mut effects = Vec::new();
    match event {
        Event::Key(key) => key_event(app, key, &mut effects),
        Event::Paste(text) => match &mut app.overlay {
            Some(Overlay::Personal(form)) => form.paste(&text),
            Some(Overlay::Composer(composer)) => {
                composer.editor.paste(&text);
                remember_draft(app);
            }
            Some(Overlay::Prompt { input } | Overlay::Palette { input, .. }) => {
                input.extend(text.chars().filter(|c| !c.is_control()).take(256));
            }
            _ => {}
        },
        Event::Resize(width, height) => app.size = (width, height),
        Event::Tick(now) => {
            app.now = now;
            if app.store_dirty {
                app.store_dirty = false;
                effects.push(Effect::SaveStore);
            }
        }
        Event::Board(view) => board_arrived(app, *view),
        Event::Offered { board, text } => {
            if app.board().is_some_and(|b| b.name == board)
                && matches!(&app.overlay,Some(Overlay::History{board:name,..}) if name==&board)
            {
                compose(app, Mode::Post, false);
                if let Some(Overlay::Composer(c)) = &mut app.overlay {
                    if c.editor.text().is_empty() {
                        c.editor = Editor::new(&text);
                        app.status =
                            "Review this file description and readers. No bytes uploaded.".into();
                    } else {
                        app.status = "Kept the existing draft. No file added.".into();
                    }
                }
            }
        }
        Event::EventWindow {
            board,
            request,
            text,
        } => {
            if app.board().is_some_and(|b| b.name == board)
                && let Some(Overlay::EventWindow {
                    board: name,
                    request: pending,
                    text: body,
                    scroll,
                }) = &mut app.overlay
                && *name == board
                && *pending == request
            {
                *body = text;
                *scroll = 0;
            }
        }
        Event::History { board, text } => {
            if app.board().is_some_and(|b| b.name == board)
                && matches!(&app.overlay,Some(Overlay::History{board:name,..}) if name==&board)
            {
                app.overlay = Some(Overlay::History {
                    board,
                    text,
                    scroll: 0,
                });
            }
        }
        Event::MarkSaved(saved) => {
            if !saved {
                app.status =
                    "Could not save the read markers. Check your place on return.".to_owned();
            }
        }
        Event::Previewed { board, result } => {
            if let Some(Overlay::Preview(preview)) = &mut app.overlay
                && preview.composer.board == board
                && preview.result.is_none()
            {
                match result {
                    Ok(value) => preview.result = Some(value),
                    Err((code, message)) => preview.error = Some(format!("{code}: {message}")),
                }
            }
        }
        Event::Posted { board, result } => posted(app, &board, result, &mut effects),
        Event::RoomDone { board: _, result } => match result {
            Ok(message) => app.status = message,
            Err((_, detail)) => app.status = detail,
        },
        Event::EditorDone(result) => match (&mut app.overlay, result) {
            (Some(Overlay::Composer(composer)), Ok(text)) => {
                let resumed = composer.editor.resumed;
                composer.editor = Editor::new(&text);
                composer.editor.resumed = resumed;
                app.status =
                    "Text from your editor is in the composer. Nothing was sent.".to_owned();
                remember_draft(app);
            }
            (_, Err(why)) => app.status = why,
            _ => {}
        },
    }
    effects
}

fn board_arrived(app: &mut App, mut view: BoardView) {
    let Some(index) = app.boards.iter().position(|board| board.name == view.name) else {
        return;
    };
    if let Some(code) = view.read_denial() {
        // An explicit refusal must never take the ordinary offline fallback.
        view.withhold(code);
        if index == app.current && app.boards[index].read_denial().is_none() {
            remember_draft(app);
            if !matches!(
                app.overlay,
                Some(Overlay::Changes { .. } | Overlay::Personal(_) | Overlay::Help { .. })
            ) {
                app.overlay = None;
            }
            app.previewing = None;
            app.view = View::Overview { selected: index };
            app.top.set(None);
            app.reading.set(None);
            app.review.set((0, 0, 0));
            app.status = READ_DENIED.into();
        }
        app.boards[index] = view;
        return;
    }
    let old = &app.boards[index];
    // Preserve the previous discovery only while offline. A fresh document may change it.
    if !view.loaded && view.retention_seconds.is_none() {
        view.retention_seconds = old.retention_seconds;
        view.expiry_max_delay_seconds = old.expiry_max_delay_seconds;
    }
    view.last_read_at = view.last_read().or_else(|| old.last_read());
    if !view.loaded && old.loaded && view.posts.is_empty() {
        view.posts = old.posts.clone();
    }
    upgrade_replies(&mut app.store, &view);
    app.boards[index] = view;
}

fn posted(
    app: &mut App,
    board: &str,
    result: Result<Value, (String, String)>,
    effects: &mut Vec<Effect>,
) {
    let composer = match &app.overlay {
        Some(Overlay::Preview(preview)) if preview.composer.board == board => {
            preview.composer.clone()
        }
        _ => {
            posted_elsewhere(app, board, &result);
            return;
        }
    };
    match result {
        Ok(value) if value["outcome"] == "recorded" => {
            app.store.board(board).drafts.remove(&composer.area);
            app.store_dirty = false;
            effects.push(Effect::SaveStore);
            app.overlay = Some(Overlay::Notice {
                title: "Recorded".to_owned(),
                lines: vec![
                    format!(
                        "Recorded on board {} as {}.",
                        board,
                        value["event_id"].as_str().unwrap_or("?")
                    ),
                    crate::RECORDED_NOTICE.to_owned(),
                ],
            });
        }
        Ok(value) if value["code"] == "preview_invalid" => {
            if let Some(Overlay::Preview(preview)) = &mut app.overlay {
                preview.sending = false;
                preview.code.clear();
                preview.error = Some(
                    "That code does not match this exact post, so nothing was sent. Check the \
                     preview and type the code it shows."
                        .to_owned(),
                );
                preview.result = Some(value);
            }
        }
        Ok(value) => {
            let outcome = value["outcome"].as_str().unwrap_or("unknown").to_owned();
            let message = value["message"].as_str().unwrap_or_default().to_owned();
            app.overlay = Some(Overlay::Notice {
                title: format!("Not recorded ({outcome})"),
                lines: vec![
                    message,
                    "Your draft is kept. Use :retry or :discard for a post whose outcome is \
                     unknown."
                        .to_owned(),
                ],
            });
        }
        Err((code, message)) => {
            app.overlay = Some(Overlay::Notice {
                title: format!("Not sent ({code})"),
                lines: vec![message, "Your draft is kept.".to_owned()],
            });
        }
    }
}

/// The answer to a post whose preview was closed while it was being sent. It is never
/// dropped: an unknown outcome or a refusal is shown in a notice when nothing else is
/// open, and in the status line otherwise, so the visitor knows to retry or discard.
fn posted_elsewhere(app: &mut App, board: &str, result: &Result<Value, (String, String)>) {
    let (title, lines) = match result {
        Ok(value) if value["outcome"] == "recorded" => {
            app.status = format!(
                "Recorded on board {} as {}.",
                board,
                value["event_id"].as_str().unwrap_or("?")
            );
            return;
        }
        Ok(value) if value["code"] == "preview_invalid" => {
            app.status =
                format!("The code did not match the post on board {board}, so nothing was sent.");
            return;
        }
        Ok(value) => (
            format!(
                "Not recorded ({})",
                value["outcome"].as_str().unwrap_or("unknown")
            ),
            vec![
                format!("Board {board}."),
                value["message"].as_str().unwrap_or_default().to_owned(),
                "Use :retry or :discard for a post whose outcome is unknown.".to_owned(),
            ],
        ),
        Err((code, message)) => (
            format!("Not sent ({code})"),
            vec![format!("Board {board}."), message.clone()],
        ),
    };
    if app.overlay.is_none() {
        app.overlay = Some(Overlay::Notice { title, lines });
    } else {
        app.status = format!("{title} on board {board}: {}", lines[1..].join(" "));
    }
}

fn remember_draft(app: &mut App) {
    let saved = match &app.overlay {
        Some(Overlay::Composer(composer)) => Some((
            composer.board.clone(),
            composer.area.clone(),
            composer.saved(),
        )),
        _ => None,
    };
    if let Some((board, area, draft)) = saved {
        let drafts = &mut app.store.board(&board).drafts;
        if draft.text.trim().is_empty() {
            drafts.remove(&area);
        } else {
            drafts.insert(area, draft);
        }
        app.store_dirty = true;
    }
}

fn key_event(app: &mut App, key: Key, effects: &mut Vec<Effect>) {
    if key == Key::Ctrl('c') {
        quit(app, effects);
        return;
    }
    if app.overlay.is_some() {
        overlay_key(app, key, effects);
        return;
    }
    if let Some(action) = app.keymap.action(key) {
        perform(app, action, effects);
    }
}

fn quit(app: &mut App, effects: &mut Vec<Effect>) {
    remember_draft(app);
    if app.store_dirty {
        app.store_dirty = false;
        effects.push(Effect::SaveStore);
    }
    effects.push(Effect::Command(Command::Quit));
    effects.push(Effect::Quit);
}

fn list_move(selected: &mut usize, len: usize, action: Action) {
    let last = len.saturating_sub(1);
    *selected = match action {
        Action::Up => selected.saturating_sub(1),
        Action::Down => (*selected + 1).min(last),
        Action::PageUp => selected.saturating_sub(10),
        Action::PageDown => (*selected + 10).min(last),
        Action::Top => 0,
        Action::JumpToNow => last,
        _ => *selected,
    };
}

const MOVES: [Action; 6] = [
    Action::Up,
    Action::Down,
    Action::PageUp,
    Action::PageDown,
    Action::Top,
    Action::JumpToNow,
];

pub fn perform(app: &mut App, action: Action, effects: &mut Vec<Effect>) {
    if app.status == "There are no links in this post." {
        app.status.clear();
    }
    if inside_post(app, action) {
        return;
    }
    match action {
        Action::Quit => quit(app, effects),
        Action::Help => app.overlay = Some(Overlay::Help { scroll: 0 }),
        Action::Palette => {
            app.overlay = Some(Overlay::Palette {
                input: String::new(),
                selected: 0,
            });
        }
        Action::Boards => {
            app.view = View::Overview {
                selected: app.current,
            };
        }
        Action::Areas => {
            app.view = View::Areas {
                selected: current_area(app),
            }
        }
        Action::NextUnread => next_unread(app, effects, true),
        Action::Skip => next_unread(app, effects, false),
        Action::Open => open(app, effects),
        Action::Back => back(app),
        Action::NextBoard | Action::PreviousBoard if !app.boards.is_empty() => {
            let count = app.boards.len();
            let next = if action == Action::NextBoard {
                (app.current + 1) % count
            } else {
                (app.current + count - 1) % count
            };
            switch_board(app, next);
            app.view = View::Areas { selected: 0 };
        }
        action if MOVES.contains(&action) => movement(app, action),
        Action::Parent => parent(app, effects),
        Action::Thread => {
            if let View::Conversation(conversation) = &mut app.view {
                conversation.thread = match conversation.thread {
                    Some(_) => None,
                    None => conversation.selected.clone(),
                };
                app.status = if conversation.thread.is_some() {
                    "Following this reply chain only. t again shows the whole conversation."
                } else {
                    "Showing the whole conversation."
                }
                .to_owned();
            }
        }
        Action::Compose => compose(app, Mode::Post, false),
        Action::Reply => compose(app, Mode::Reply, false),
        Action::PrivateReply => compose(app, Mode::Private, false),
        Action::QuoteReply => compose(app, Mode::Reply, true),
        Action::KeyInfo => match app.selected_post() {
            Some(post) => {
                app.overlay = Some(Overlay::KeyInfo {
                    post: post.id,
                    scroll: 0,
                })
            }
            None => app.status = "Select a post first.".to_owned(),
        },
        Action::Powers => {
            app.overlay = Some(Overlay::Powers { scroll: 0 });
        }
        Action::Links => match app.selected_post() {
            Some(post) if !post.links.is_empty() => {
                app.overlay = Some(Overlay::Links {
                    post: post.id,
                    selected: 0,
                    confirming: false,
                });
            }
            Some(_) => app.status = "There are no links in this post.".to_owned(),
            None => app.status = "Select a post first.".to_owned(),
        },
        Action::Mute => mute(app, effects),
        Action::ShowMuted => {
            app.show_muted = !app.show_muted;
            app.status = if app.show_muted {
                "Showing posts from muted authors, marked [muted]."
            } else {
                "Hiding posts from muted authors."
            }
            .to_owned();
        }
        Action::Bookmark => bookmark(app, effects),
        Action::Bookmarks => app.view = View::Bookmarks { selected: 0 },
        Action::Search => {
            app.overlay = Some(Overlay::Prompt {
                input: String::new(),
            });
        }
        Action::CatchUp => catch_up(app, effects),
        Action::Undo => match app.undo.take() {
            Some((board, ids)) => {
                set_read(app, &board, &ids, false, effects);
                app.status = format!("Undone: {} posts are unread again.", ids.len());
            }
            None => app.status = "There is no catch-up to undo.".to_owned(),
        },
        Action::MarkUnread => match app.selected_post() {
            Some(post) if !post.own => {
                let board = app.board_name();
                set_read(app, &board, &[post.id], false, effects);
                app.status = "Marked unread, on this machine only.".to_owned();
            }
            _ => app.status = "Select a post by someone else first.".to_owned(),
        },
        Action::Profile => effects.push(Effect::LocalProfile { save: false }),
        Action::Question => app.overlay = Some(Overlay::Question(super::personal::week(app.now))),
        Action::Theme => {
            let selected = app
                .themes
                .iter()
                .position(|theme| theme.name == app.theme().name)
                .unwrap_or(0);
            app.previewing = Some(selected);
            app.overlay = Some(Overlay::Themes { selected });
        }
        Action::Layout => {
            app.layout = app.layout % 3 + 1;
            app.store.layout = Some(app.layout);
            effects.push(Effect::SaveStore);
            app.status = format!("{} pane layout.", app.layout);
        }
        Action::Refresh => {
            effects.push(Effect::Command(Command::Poll));
            app.status =
                "Reading every board now (a board read by hand in the last 5 seconds is not read again).".to_owned();
        }
        Action::Retry | Action::Discard => {
            let board = app.board_name();
            if app.board().is_some_and(|b| b.posting != Posting::Open) {
                app.status = "Posting is not available on this board.".to_owned();
            } else {
                effects.push(Effect::Command(if action == Action::Retry {
                    Command::Retry { board }
                } else {
                    Command::Discard { board }
                }));
                app.overlay = Some(Overlay::Preview(Box::new(Preview {
                    composer: blank_composer(app),
                    result: Some(Value::Null),
                    error: None,
                    code: String::new(),
                    sending: true,
                })));
            }
        }
        _ => {}
    }
}

fn blank_composer(app: &App) -> Composer {
    Composer {
        board: app.board_name(),
        area: String::new(),
        mode: Mode::Post,
        re: None,
        to: Vec::new(),
        everyone: false,
        room: None,
        room_id: None,
        editor: Editor::new(""),
    }
}

/// Switch boards. The composer and any preview close; their draft stays with its board.
pub fn switch_board(app: &mut App, index: usize) {
    if index == app.current || index >= app.boards.len() {
        return;
    }
    let closing = matches!(
        app.overlay,
        Some(Overlay::Composer(_) | Overlay::Preview(_))
    );
    remember_draft(app);
    let from = app.board_name();
    app.overlay = None;
    app.previewing = None;
    app.current = index;
    app.top.set(None);
    app.status = if closing {
        format!("The composer closed on the board switch. The draft stays with board {from}.")
    } else {
        format!("Board {}.", app.board_name())
    };
}

fn current_area(app: &App) -> usize {
    match (&app.view, app.board()) {
        (View::Conversation(open), Some(board)) => app
            .areas(board)
            .iter()
            .position(|area| area.key == open.area)
            .unwrap_or(0),
        (View::Areas { selected }, _) => *selected,
        _ => 0,
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Reading {
    pub board: String,
    pub post: String,
    pub offset: usize,
    pub limit: usize,
    pub step: usize,
}

// Scroll the selected post to its edge before advancing to another. Never
// borrow another board's position when two boards happen to reuse an ID.
fn inside_post(app: &mut App, action: Action) -> bool {
    let Some(mut page) = app.reading.take() else {
        return false;
    };
    let View::Conversation(open) = &app.view else {
        return false;
    };
    if page.board != app.board_name() || open.selected.as_ref() != Some(&page.post) {
        return false;
    }
    let next = match action {
        Action::Up => page.offset.saturating_sub(1),
        Action::Down => page.offset.saturating_add(1).min(page.limit),
        Action::PageUp => page.offset.saturating_sub(page.step),
        Action::PageDown => page.offset.saturating_add(page.step).min(page.limit),
        Action::Top | Action::JumpToNow => return false,
        _ => page.offset,
    };
    let moved = next != page.offset;
    page.offset = next;
    app.reading.set(Some(page));
    moved
}

fn movement(app: &mut App, action: Action) {
    let areas = app
        .board()
        .map(|board| app.areas(board))
        .unwrap_or_default();
    let board_count = app.boards.len();
    let bookmark_count = app.bookmarks(&app.board_name()).len();
    let visible = match &app.view {
        View::Conversation(conversation) => app
            .board()
            .map(|board| app.visible(board, conversation))
            .unwrap_or_default(),
        _ => Vec::new(),
    };
    match &mut app.view {
        View::Overview { selected } => list_move(selected, board_count, action),
        View::Areas { selected } => list_move(selected, areas.len(), action),
        View::Bookmarks { selected } => list_move(selected, bookmark_count, action),
        View::Search {
            results, selected, ..
        } => list_move(selected, results.len(), action),
        View::Conversation(conversation) => {
            if visible.is_empty() {
                return;
            }
            let mut index = conversation
                .selected
                .as_deref()
                .and_then(|id| visible.iter().position(|post| post.id == id))
                .unwrap_or(0);
            if action == Action::JumpToNow {
                conversation.back = conversation.selected.clone();
            }
            let step = match action {
                Action::PageUp | Action::PageDown => 5,
                _ => 1,
            };
            index = match action {
                Action::Up | Action::PageUp => index.saturating_sub(step),
                Action::Down | Action::PageDown => (index + step).min(visible.len() - 1),
                Action::Top => 0,
                _ => visible.len() - 1,
            };
            conversation.selected = Some(visible[index].id.clone());
        }
    }
}

fn back(app: &mut App) {
    let view = std::mem::replace(&mut app.view, View::Overview { selected: 0 });
    app.view = match view {
        View::Conversation(mut conversation) if conversation.back.is_some() => {
            conversation.selected = conversation.back.take();
            app.status = "Back to where you were reading.".to_owned();
            View::Conversation(conversation)
        }
        View::Conversation(mut conversation) if conversation.thread.is_some() => {
            conversation.thread = None;
            View::Conversation(conversation)
        }
        View::Conversation(conversation) => {
            app.top.set(None);
            *conversation.came_from
        }
        View::Search { .. } | View::Bookmarks { .. } => View::Areas { selected: 0 },
        View::Areas { .. } => View::Overview {
            selected: app.current,
        },
        overview @ View::Overview { .. } => overview,
    };
}

fn set_read(app: &mut App, board: &str, ids: &[String], read: bool, effects: &mut Vec<Effect>) {
    if ids.is_empty() {
        return;
    }
    if let Some(view) = app.boards.iter_mut().find(|view| view.name == board) {
        for post in &mut view.posts {
            if ids.contains(&post.id) && !post.own {
                post.unread = !read;
            }
        }
    }
    effects.push(Effect::Command(Command::Mark {
        board: board.to_owned(),
        ids: ids.to_vec(),
        read,
    }));
}

/// Open a conversation at its first unread post, with the divider there. The posts in it
/// are then marked read, locally.
pub fn open_area(app: &mut App, area: &str, at: Option<String>, effects: &mut Vec<Effect>) {
    let Some(board) = app.board() else {
        return;
    };
    let came_from = match &app.view {
        View::Conversation(conversation) => conversation.came_from.clone(),
        other => Box::new(other.clone()),
    };
    let mut conversation = Conversation {
        area: area.to_owned(),
        selected: None,
        divider: None,
        back: None,
        thread: None,
        came_from,
    };
    let visible = app.visible(board, &conversation);
    let first_unread = visible
        .iter()
        .find(|post| post.unread)
        .map(|post| post.id.clone());
    conversation.divider = first_unread.clone();
    conversation.selected = at
        .or(first_unread)
        .or_else(|| visible.last().map(|post| post.id.clone()));
    let unread: Vec<String> = visible
        .iter()
        .filter(|post| post.unread)
        .map(|post| post.id.clone())
        .collect();
    let name = board.name.clone();
    app.top.set(None);
    app.view = View::Conversation(conversation);
    set_read(app, &name, &unread, true, effects);
    app.skipped
        .retain(|(board, key)| !(board == &name && key == area));
}

fn open(app: &mut App, effects: &mut Vec<Effect>) {
    match app.view.clone() {
        View::Overview { selected } => {
            switch_board(app, selected);
            app.view = View::Areas { selected: 0 };
        }
        View::Areas { selected } => {
            let areas = app
                .board()
                .map(|board| app.areas(board))
                .unwrap_or_default();
            if let Some(area) = areas.get(selected) {
                open_area(app, &area.key, None, effects);
            }
        }
        View::Search { .. } | View::Bookmarks { .. } => {
            if let Some(post) = app.selected_post() {
                open_area(app, &post.area, Some(post.id), effects);
            }
        }
        View::Conversation(_) => perform(app, Action::Links, effects),
    }
}

fn parent(app: &mut App, effects: &mut Vec<Effect>) {
    let Some(post) = app.selected_post() else {
        app.status = "Select a post first.".to_owned();
        return;
    };
    let Some(parent) = post.parent.clone() else {
        app.status = "This post does not reply to another.".to_owned();
        return;
    };
    let found = app.board().and_then(|board| board.post(&parent)).cloned();
    match found {
        Some(found) => {
            let same = matches!(&app.view, View::Conversation(c) if c.area == found.area);
            if same && let View::Conversation(conversation) = &mut app.view {
                conversation.back = conversation.selected.clone();
                conversation.selected = Some(found.id);
            } else {
                open_area(app, &found.area, Some(found.id), effects);
            }
            app.status = "The post this replies to. Esc returns.".to_owned();
        }
        None => {
            app.status = "Parent not visible to you: it may not exist, may not be addressed to \
                          you, or may no longer be kept."
                .to_owned();
        }
    }
}

/// The next unread conversation across every board, most important first: replies to you,
/// then direct notes, then the rest. Skipped ones wait until nothing else is left.
fn candidate(app: &App) -> Option<(usize, Area)> {
    let count = app.boards.len();
    let mut best: Option<(u8, usize, i64, usize, Area)> = None;
    for offset in 0..count {
        let index = (app.current + offset) % count;
        let board = &app.boards[index];
        let muted = app.muted(&board.name);
        for area in app.areas(board) {
            if area.unread == 0
                || app
                    .skipped
                    .contains(&(board.name.clone(), area.key.clone()))
            {
                continue;
            }
            let posts = board.posts.iter().filter(|post| {
                post.area == area.key && post.unread && !muted.contains(&post.author_id)
            });
            let mut priority = 2;
            let mut first = i64::MAX;
            for post in posts {
                first = first.min(post.sequence);
                if post.reply_to_me {
                    priority = 0;
                } else if priority > 1 && (post.area_kind == "mail" || post.area_kind == "group") {
                    priority = 1;
                }
            }
            let key = (priority, offset, first);
            if best
                .as_ref()
                .is_none_or(|(p, o, f, _, _)| key < (*p, *o, *f))
            {
                best = Some((priority, offset, first, index, area));
            }
        }
    }
    best.map(|(_, _, _, index, area)| (index, area))
}

fn next_unread(app: &mut App, effects: &mut Vec<Effect>, open: bool) {
    match candidate(app) {
        Some((index, area)) => {
            let name = app.boards[index].name.clone();
            if open {
                let selected = if index == app.current {
                    current_area(app)
                } else {
                    0
                };
                switch_board(app, index);
                app.view = View::Areas { selected };
                open_area(app, &area.key, None, effects);
                app.status = format!(
                    "{} unread in {} on {}.",
                    area.unread,
                    shorten(&area.label, 32),
                    name
                );
            } else {
                app.skipped.insert((name.clone(), area.key.clone()));
                app.status = format!(
                    "Skipped {} on {}: {} posts left unread.",
                    shorten(&area.label, 32),
                    name,
                    area.unread
                );
            }
        }
        None if !app.skipped.is_empty() => {
            let count = app.skipped.len();
            app.skipped.clear();
            app.status = format!(
                "Nothing unread except {count} skipped conversations. G again starts over with them."
            );
        }
        None if app.boards.iter().any(|b| !b.loaded || b.error.is_some()) => {
            app.status = "Unread count incomplete. Check the board status.".to_owned();
        }
        None => app.status = "Nothing unread on any board.".to_owned(),
    }
}

fn compose(app: &mut App, mode: Mode, quote: bool) {
    let Some(board) = app.board().cloned() else {
        return;
    };
    if board.read_denial().is_some() {
        app.status = READ_DENIED.into();
        return;
    }
    if let Posting::Closed(reason) = &board.posting {
        app.overlay = Some(Overlay::Notice {
            title: format!("Posting unavailable on {}", board.name),
            lines: vec![
                reason.clone(),
                "You can still read, search, bookmark and mute here.".to_owned(),
            ],
        });
        return;
    }
    let selected = app.selected_post();
    let area = match (&app.view, &selected) {
        // A thread can cross from a hosted room into a direct conversation.
        // Replies follow the selected parent. New posts stay in the open area.
        (View::Conversation(conversation), _) if mode == Mode::Post => {
            Some(conversation.area.clone())
        }
        (_, Some(post)) => Some(post.area.clone()),
        (View::Areas { selected }, None) => app
            .areas(&board)
            .get(*selected)
            .map(|area| area.key.clone()),
        _ => None,
    };
    if mode != Mode::Post && selected.is_none() {
        app.status = "Select a post to reply to first.".to_owned();
        return;
    }
    let sample = selected
        .as_ref()
        .filter(|p| Some(&p.area) == area.as_ref())
        .or_else(|| {
            area.as_deref()
                .and_then(|key| board.posts.iter().find(|post| post.area == key))
        });
    let hosted_room_id = area
        .as_deref()
        .and_then(|k| k.strip_prefix("room_id:"))
        .map(str::to_owned)
        .or_else(|| sample.and_then(|p| p.room_id.clone()));
    if let Some(ref rid) = hosted_room_id
        && let Some(hosted) = board.hosted_room(rid)
    {
        if hosted.archived {
            app.overlay = Some(Overlay::Notice {
                title: format!("{} is archived", hosted.name),
                lines: vec![
                    format!("Room id: {}", hosted.room_id),
                    "This persistent room is archived and read-only.".to_owned(),
                ],
            });
            return;
        }
        if hosted.role_of(&board.principal).is_none() {
            app.status = format!(
                "Join {} before posting (:room join).",
                shorten(&hosted.name, 32)
            );
            return;
        }
    }
    let (mut everyone, mut to, room) = match (&hosted_room_id, sample) {
        (Some(rid), _) if mode == Mode::Post => {
            let members = board
                .hosted_room(rid)
                .map(|r| r.members.iter().map(|(p, _)| p.clone()).collect())
                .unwrap_or_default();
            (false, members, None)
        }
        (_, Some(post)) if post.area_kind == "room" && mode == Mode::Post => {
            (true, Vec::new(), post.room.clone())
        }
        (_, Some(post)) => (
            false,
            post.to
                .iter()
                .chain(std::iter::once(&post.author_id))
                .filter(|item| **item != board.principal)
                .cloned()
                .collect::<BTreeSet<_>>()
                .into_iter()
                .collect(),
            post.room.clone(),
        ),
        (_, None) => (true, Vec::new(), None),
    };
    if mode == Mode::Private {
        let Some(author) = selected.as_ref().and_then(|post| post.principal.clone()) else {
            app.status = "This post has no principal to reply to privately.".to_owned();
            return;
        };
        everyone = false;
        to = vec![author];
    }
    if everyone {
        to = board.roster.clone();
    }
    let parent = (mode != Mode::Post)
        .then(|| selected.as_ref().map(|post| post.id.clone()))
        .flatten();
    let key = draft_key_with_room_id(
        &board,
        &to,
        room.as_deref(),
        hosted_room_id.as_deref(),
        parent.as_deref(),
    );
    let kept = app
        .store
        .board_ref(&board.name)
        .and_then(|local| local.drafts.get(&key))
        .cloned();
    // Legacy screen keys combine topic and room id in one string. A
    // literal topic can match that string without naming the same room.
    if kept
        .as_ref()
        .is_some_and(|d| !belongs(&board, &key, d) || d.room_id != hosted_room_id || d.room != room)
    {
        app.status =
            "Conflicting saved draft. Nothing was replaced. Check the local screen file.".into();
        return;
    }
    let mut composer = Composer {
        board: board.name.clone(),
        area: key,
        mode,
        re: parent,
        to,
        everyone,
        room,
        room_id: hosted_room_id,
        editor: Editor::new(""),
    };
    match kept {
        Some(draft) => {
            composer = resume(&board, key_for_draft(&board, &draft), draft);
            app.status = if quote {
                "Saved draft restored. Your text was not replaced by a quote."
            } else {
                "Your saved draft for this conversation. Nothing was sent."
            }
            .to_owned();
        }
        _ if quote => {
            let post = selected.expect("a selected post");
            let mut text = format!("{} wrote at {}:\n", post.author, post.time);
            for line in post.text.lines() {
                text.push_str("> ");
                text.push_str(line);
                text.push('\n');
            }
            text.push('\n');
            composer.editor = Editor::new(&text);
        }
        _ => {}
    }
    app.overlay = Some(Overlay::Composer(composer));
}

// The screen store spans accounts. Move only keys proven to belong to this
// profile and leave other profiles untouched until their board is opened.
fn upgrade_replies(store: &mut Store, board: &BoardView) {
    if board.principal.is_empty() || board.kind != BoardKind::Private {
        return;
    }
    let Some(local) = store.boards.get_mut(&board.name) else {
        return;
    };
    let moves: Vec<_> = local
        .drafts
        .iter()
        .filter(|(id, d)| {
            d.re.is_some()
                && !d.everyone
                && **id == draft_key(board, &d.to, d.room.as_deref(), None)
        })
        .map(|(id, d)| (id.clone(), key_for_draft(board, d)))
        .collect();
    for (old, new) in moves {
        if !local.drafts.contains_key(&new)
            && let Some(d) = local.drafts.remove(&old)
        {
            local.drafts.insert(new, d);
        }
    }
}

pub(super) fn draft_key(
    board: &BoardView,
    to: &[String],
    room: Option<&str>,
    parent: Option<&str>,
) -> String {
    let mut readers = to.to_vec();
    readers.push(board.principal.clone());
    format!(
        "{}:{}",
        board.profile_binding.as_deref().unwrap_or(&board.principal),
        crate::drafts::key(&readers, room, parent)
    )
}

fn draft_key_with_room_id(
    board: &BoardView,
    to: &[String],
    room: Option<&str>,
    room_id: Option<&str>,
    parent: Option<&str>,
) -> String {
    match room_id {
        Some(rid) => {
            let scoped = room
                .map(|r| format!("{r}|{rid}"))
                .unwrap_or_else(|| rid.to_owned());
            draft_key(board, to, Some(&scoped), parent)
        }
        None => draft_key(board, to, room, parent),
    }
}

fn key_for_draft(board: &BoardView, d: &SavedDraft) -> String {
    draft_key_with_room_id(
        board,
        &d.to,
        d.room.as_deref(),
        d.room_id.as_deref(),
        d.re.as_deref(),
    )
}

pub(super) fn belongs(board: &BoardView, key: &str, d: &SavedDraft) -> bool {
    !d.everyone && key == key_for_draft(board, d)
}

fn resume(board: &BoardView, area: String, d: SavedDraft) -> Composer {
    let mut editor = Editor::new(&d.text);
    editor.resumed = true;
    Composer {
        board: board.name.clone(),
        area,
        mode: Mode::parse(&d.mode),
        re: d.re,
        to: d.to,
        everyone: false,
        room: d.room,
        room_id: d.room_id,
        editor,
    }
}

fn drafts(app: &mut App, which: &str) {
    let Some(board) = app
        .board()
        .filter(|b| b.kind == BoardKind::Private && b.loaded && !b.principal.is_empty())
    else {
        app.status = "Open the saved board first.".into();
        return;
    };
    let mut lines = vec![];
    for (key, d) in app
        .store
        .board_ref(&board.name)
        .into_iter()
        .flat_map(|local| &local.drafts)
    {
        if !belongs(board, key, d) {
            continue;
        }
        let number = lines.len() + 1;
        if which == number.to_string() {
            if board.posting != Posting::Open {
                app.status = "Posting unavailable.".into();
                return;
            }
            app.overlay = Some(Overlay::Composer(resume(board, key.clone(), d.clone())));
            app.status = "Local draft. Check the readers and preview again.".into();
            return;
        }
        let text = crate::text::shorten(&plain(&d.text.replace(['\n', '\t'], " "), false), 60);
        let mut readers = d.to.clone();
        readers.push(board.principal.clone());
        readers.sort();
        readers.dedup();
        lines.push(format!(
            "{number}   {}   {}{}{}   | {text}",
            plain(&readers.join(", "), false),
            d.room_id
                .as_deref()
                .map(|id| format!("Persistent room {}   ", plain(id, false)))
                .unwrap_or_default(),
            plain(d.room.as_deref().unwrap_or("(no topic)"), false),
            d.re.as_deref()
                .map(|id| format!("   Reply to {}", plain(id, false)))
                .unwrap_or_default()
        ));
    }
    if lines.is_empty() {
        app.status = "No saved screen drafts for this account.".into();
        return;
    }
    if !which.is_empty() {
        app.status = "Use :drafts to list saved screen drafts.".into();
        return;
    }
    app.overlay = Some(Overlay::Drafts {
        text: format!(
            ":drafts NUMBER to edit and preview again.\n{}",
            lines.join("\n")
        ),
        scroll: 0,
    });
}

fn mute(app: &mut App, effects: &mut Vec<Effect>) {
    let Some(post) = app.selected_post() else {
        app.status = "Select a post first.".to_owned();
        return;
    };
    if post.own {
        app.status = "That is your own post.".to_owned();
        return;
    }
    let name = app.board_name();
    let muted = &mut app.store.board(&name).muted;
    let now_muted = if muted.remove(&post.author_id) {
        false
    } else if muted.len() < MAX_LIST {
        muted.insert(post.author_id.clone());
        true
    } else {
        app.status = "Too many muted authors on this board.".to_owned();
        return;
    };
    effects.push(Effect::SaveStore);
    app.status = if now_muted {
        format!(
            "Muted {} on this machine only. Nobody is told. M shows muted posts.",
            shorten(&post.author, 40)
        )
    } else {
        format!("Unmuted {}.", shorten(&post.author, 40))
    };
}

fn bookmark(app: &mut App, effects: &mut Vec<Effect>) {
    let Some(post) = app.selected_post() else {
        app.status = "Select a post first.".to_owned();
        return;
    };
    let name = app.board_name();
    let marks = &mut app.store.board(&name).bookmarks;
    let added = if marks.remove(&post.id) {
        false
    } else if marks.len() < MAX_LIST {
        marks.insert(post.id.clone());
        true
    } else {
        app.status = "Too many bookmarks on this board.".to_owned();
        return;
    };
    effects.push(Effect::SaveStore);
    app.status = if added {
        "Bookmarked on this machine. ' lists bookmarks."
    } else {
        "Bookmark removed."
    }
    .to_owned();
}

fn catch_up(app: &mut App, effects: &mut Vec<Effect>) {
    let Some(board) = app.board().cloned() else {
        return;
    };
    let areas = app.areas(&board);
    let scope: Option<String> = match &app.view {
        View::Conversation(conversation) => Some(conversation.area.clone()),
        View::Areas { selected } => areas.get(*selected).map(|area| area.key.clone()),
        _ => None,
    };
    let ids: Vec<String> = board
        .posts
        .iter()
        .filter(|post| post.unread && scope.as_ref().is_none_or(|area| &post.area == area))
        .map(|post| post.id.clone())
        .collect();
    if ids.is_empty() {
        app.status = "Nothing unread here.".to_owned();
        return;
    }
    app.status = format!(
        "Caught up: {} posts marked read on this machine. u undoes it.",
        ids.len()
    );
    set_read(app, &board.name, &ids, true, effects);
    app.undo = Some((board.name, ids));
}

fn search(app: &mut App, query: &str) {
    let Some(board) = app.board() else {
        return;
    };
    let wanted = query.to_lowercase();
    let muted = app.muted(&board.name);
    let results: Vec<String> = board
        .posts
        .iter()
        .filter(|post| app.show_muted || !muted.contains(&post.author_id))
        .filter(|post| {
            post.text.to_lowercase().contains(&wanted)
                || post.author.to_lowercase().contains(&wanted)
                || post.area_label.to_lowercase().contains(&wanted)
        })
        .map(|post| post.id.clone())
        .collect();
    app.status = format!(
        "{} posts held on this machine match. No query was sent anywhere.",
        results.len()
    );
    app.view = View::Search {
        query: query.to_owned(),
        results,
        selected: 0,
    };
}

/// Palette entries for what has been typed: (label, what Enter does).
pub fn palette_entries(input: &str) -> Vec<(String, String)> {
    let word = input.split_whitespace().next().unwrap_or_default();
    let mut scored: Vec<(i32, String, String)> = Vec::new();
    for item in ACTIONS {
        if let Some(score) = fuzzy(word, item.name) {
            scored.push((score, item.name.to_owned(), item.help.to_owned()));
        }
    }
    for (name, help) in ARGUMENT_COMMANDS {
        if let Some(score) = fuzzy(word, name) {
            scored.push((score, (*name).to_owned(), (*help).to_owned()));
        }
    }
    scored.sort_by(|left, right| right.0.cmp(&left.0).then(left.1.cmp(&right.1)));
    scored
        .into_iter()
        .map(|(_, name, help)| (name, help))
        .collect()
}

/// Run one palette line, such as `theme amber` or `next-unread`.
pub fn run_command(app: &mut App, line: &str, effects: &mut Vec<Effect>) {
    let mut words = line.trim().splitn(2, char::is_whitespace);
    let name = words.next().unwrap_or_default();
    let rest = words.next().unwrap_or_default().trim();
    match name {
        "drafts" => drafts(app, rest),
        "changes" => app.overlay = Some(Overlay::Changes { scroll: 0 }),
        "file" => {
            let Some(board) = app
                .board()
                .filter(|b| b.file_limit.is_some() && b.error.is_none())
                .map(|b| b.name.clone())
            else {
                app.status = "No file capability advertised.".into();
                return;
            };
            let args: Vec<_> = if let Some(path) = rest.strip_prefix("offer ") {
                vec!["offer".to_owned(), path.trim().to_owned()]
            } else {
                rest.split_whitespace().map(str::to_owned).collect()
            };
            if !(2..=4).contains(&args.len()) {
                app.status =
                    "Use :file offer PATH, info ID, read ID [OFFSET], save ID PATH or upload ID PATH [CODE]."
                        .into();
                return;
            }
            app.overlay = Some(Overlay::History {
                board: board.clone(),
                text: "File action in progress...".into(),
                scroll: 0,
            });
            effects.push(Effect::Command(Command::File { board, args }));
        }
        "history" => {
            let Some(board) = app.board().map(|b| b.name.clone()) else {
                return;
            };
            let args: Vec<_> = rest.split_whitespace().map(str::to_owned).collect();
            if args.first().is_some_and(|word| word == "event") {
                if args.len() != 2 {
                    app.status = "Use :history event EVENT_ID.".into();
                    return;
                }
                app.window_request = app.window_request.wrapping_add(1);
                let request = app.window_request;
                app.overlay = Some(Overlay::EventWindow {
                    board: board.clone(),
                    request,
                    text: "Loading source...".into(),
                    scroll: 0,
                });
                effects.push(Effect::Command(Command::EventWindow {
                    board,
                    request,
                    id: args[1].clone(),
                }));
                return;
            }
            if args.len() > 3 {
                app.status =
                    "Use :history newest, oldest, earlier, later, resume or event EVENT_ID.".into();
                return;
            }
            app.overlay = Some(Overlay::History {
                board: board.clone(),
                text: "Loading history...".into(),
                scroll: 0,
            });
            effects.push(Effect::Command(Command::History { board, args }));
        }
        "notes" => {
            let Some(board) = app.board().map(|b| b.name.clone()) else {
                return;
            };
            app.overlay = Some(Overlay::History {
                board: board.clone(),
                text: "Loading local notes...".into(),
                scroll: 0,
            });
            effects.push(Effect::Command(Command::Notes { board }));
        }
        "forget" => {
            let Some(board) = app.board().map(|b| b.name.clone()) else {
                return;
            };
            app.overlay = Some(Overlay::History {
                board: board.clone(),
                text: "Checking local copies for this board...".into(),
                scroll: 0,
            });
            effects.push(Effect::Command(Command::Forget { board }));
        }
        "games" | "play" => {
            let Some(board) = app
                .board()
                .filter(|b| !b.activities.is_empty() && b.error.is_none())
            else {
                app.status = "No activities advertised.".into();
                return;
            };
            if name == "play" {
                if let Some(a) = board.activities.iter().find(|a| a.id == rest)
                    && let Some(binding) = &board.profile_binding
                {
                    effects.push(Effect::Launch {
                        binding: binding.clone(),
                        activity: a.clone(),
                    });
                } else {
                    app.status = "Choose an advertised id with :games.".into();
                }
                return;
            }
            let mut lines=vec!["Separate access. :games ID for details. :play ID starts a configured local launcher.".into()];
            for a in &board.activities {
                if rest.is_empty() {
                    lines.push(format!("{}  {}", a.id, a.name))
                } else if rest == a.id {
                    lines.extend([
                        a.name.clone(),
                        a.description.clone(),
                        a.launch.label().into(),
                    ]);
                }
            }
            app.overlay = Some(Overlay::Notice {
                title: "Games and activities".into(),
                lines,
            });
        }
        "theme" | "board-theme" => {
            let local = name == "board-theme";
            if local && rest == "default" {
                let board = app.board_name();
                app.store.board(&board).theme = None;
                effects.push(Effect::SaveStore);
                app.status = "This board uses the machine's theme again.".to_owned();
                return;
            }
            match app.themes.iter().position(|theme| theme.name == rest) {
                Some(index) => match app.themes[index].refused.clone() {
                    Some(why) => {
                        app.status = format!("Theme {rest} refused: {why}.");
                    }
                    None => {
                        if local {
                            let board = app.board_name();
                            app.store.board(&board).theme = Some(rest.to_owned());
                        } else {
                            app.store.theme = Some(rest.to_owned());
                        }
                        effects.push(Effect::SaveStore);
                        app.status = format!("Theme {rest}.");
                    }
                },
                None => {
                    app.status = format!("No theme named {}.", shorten(&plain(rest, false), 32))
                }
            }
        }
        "theme-export" => match app.themes.iter().find(|theme| theme.name == rest) {
            Some(theme) => {
                let mut copy = theme.clone();
                let base: String = theme.name.chars().take(27).collect();
                copy.name = format!("{base}-mine");
                copy.title = shorten(&format!("{} (your copy)", theme.title), 64);
                effects.push(Effect::ExportTheme {
                    text: super::theme::export(&copy),
                    name: copy.name,
                });
            }
            None => app.status = format!("No theme named {}.", shorten(&plain(rest, false), 32)),
        },
        "highlight" | "unhighlight" => {
            let word = rest.to_lowercase();
            if word.is_empty() || plain(&word, false) != word || word.chars().count() > 64 {
                app.status = "A highlight is one plain word or phrase.".to_owned();
                return;
            }
            let board = app.board_name();
            let list = &mut app.store.board(&board).highlights;
            list.retain(|item| *item != word);
            if name == "highlight" {
                if list.len() >= MAX_HIGHLIGHTS {
                    app.status = "Too many highlights on this board.".to_owned();
                    return;
                }
                list.push(word.clone());
                app.status = format!("Posts mentioning \"{word}\" are marked with *.");
            } else {
                app.status = format!("\"{word}\" is no longer highlighted.");
            }
            effects.push(Effect::SaveStore);
        }
        "search" if !rest.is_empty() => search(app, rest),
        "room" => {
            let Some(board) = app
                .board()
                .filter(|b| b.kind == BoardKind::Private && b.loaded)
            else {
                app.status = "Open a loaded private board first.".to_owned();
                return;
            };
            if !board.rooms_v1 {
                app.status =
                    "This board does not advertise persistent rooms (rooms.v1).".to_owned();
                return;
            }
            let selected_room_id = match &app.view {
                View::Conversation(c) => c.area.strip_prefix("room_id:").map(str::to_owned),
                View::Areas { selected } => app
                    .areas(board)
                    .get(*selected)
                    .and_then(|area| area.room_id.clone()),
                _ => None,
            };
            let mut parts = rest.splitn(2, char::is_whitespace);
            let sub = parts.next().unwrap_or_default().trim();
            let arg = parts.next().map(str::trim).unwrap_or_default();
            let board_name = board.name.clone();
            let op = match sub {
                "create" if !arg.is_empty() => RoomOpOwned::Create {
                    name: arg.to_owned(),
                    description: None,
                    history_visibility: Some("addressed_at_send_time".to_owned()),
                },
                "join" | "decline" | "leave" | "archive" => {
                    let Some(rid) = selected_room_id else {
                        app.status = "Select or open a persistent room first.".to_owned();
                        return;
                    };
                    match sub {
                        "join" => RoomOpOwned::Join { room_id: rid },
                        "decline" => RoomOpOwned::Decline { room_id: rid },
                        "leave" => RoomOpOwned::Leave { room_id: rid },
                        _ => RoomOpOwned::Archive { room_id: rid },
                    }
                }
                "rename" if !arg.is_empty() => {
                    let Some(rid) = selected_room_id else {
                        app.status = "Select or open a persistent room first.".to_owned();
                        return;
                    };
                    RoomOpOwned::Rename {
                        room_id: rid,
                        name: arg.to_owned(),
                    }
                }
                "invite" if !arg.is_empty() => {
                    let Some(rid) = selected_room_id else {
                        app.status = "Select or open a persistent room first.".to_owned();
                        return;
                    };
                    RoomOpOwned::Invite {
                        room_id: rid,
                        target_principal: arg.to_owned(),
                    }
                }
                _ => {
                    app.status =
                        "Use :room create NAME | join | decline | leave | rename NAME | invite PRINCIPAL | archive"
                            .to_owned();
                    return;
                }
            };
            app.status = "Sending room operation...".to_owned();
            effects.push(Effect::Command(Command::RoomOp {
                board: board_name,
                op,
            }));
        }
        "board" => match app.boards.iter().position(|board| board.name == rest) {
            Some(index) => {
                switch_board(app, index);
                app.view = View::Areas { selected: 0 };
            }
            None => app.status = format!("No board named {}.", shorten(&plain(rest, false), 32)),
        },
        "layout" => match rest.parse::<u8>() {
            Ok(panes @ 1..=3) => {
                app.layout = panes;
                app.store.layout = Some(panes);
                effects.push(Effect::SaveStore);
                app.status = format!("{panes} pane layout.");
            }
            _ => app.status = "layout takes 1, 2 or 3.".to_owned(),
        },
        other => match super::keymap::by_name(other) {
            Some(action) => perform(app, action, effects),
            None => {
                app.status = format!(
                    "No action named {}. : lists them all.",
                    shorten(&plain(other, false), 32)
                );
            }
        },
    }
}

fn overlay_key(app: &mut App, key: Key, effects: &mut Vec<Effect>) {
    let Some(overlay) = app.overlay.take() else {
        return;
    };
    app.overlay = match overlay {
        Overlay::Personal(mut form) => match key {
            Key::Esc => None,
            Key::Ctrl('s') => {
                effects.push(Effect::LocalProfile { save: true });
                Some(Overlay::Personal(form))
            }
            _ => {
                form.key(key);
                Some(Overlay::Personal(form))
            }
        },
        Overlay::Question(index) => match key {
            Key::Esc | Key::Char('q') => None,
            Key::Right | Key::Char(' ') | Key::Enter => Some(Overlay::Question(
                (index + 1) % super::personal::QUESTIONS.len(),
            )),
            _ => Some(Overlay::Question(index)),
        },
        mut sheet @ (Overlay::History { .. }
        | Overlay::EventWindow { .. }
        | Overlay::Drafts { .. }) => {
            let (Overlay::History { scroll, .. }
            | Overlay::EventWindow { scroll, .. }
            | Overlay::Drafts { scroll, .. }) = &mut sheet
            else {
                unreachable!()
            };
            let next = match key {
                Key::Down | Key::Char('j') => scroll.saturating_add(1),
                Key::Up | Key::Char('k') => scroll.saturating_sub(1),
                Key::PageDown => scroll.saturating_add(10),
                Key::PageUp => scroll.saturating_sub(10),
                _ => *scroll,
            };
            if matches!(key, Key::Esc | Key::Char('q')) {
                None
            } else {
                *scroll = next;
                Some(sheet)
            }
        }
        Overlay::Help { scroll } => match key {
            Key::Esc | Key::Char('?' | 'q') | Key::F(1) => None,
            Key::Down | Key::Char('j') => Some(Overlay::Help { scroll: scroll + 1 }),
            Key::Up | Key::Char('k') => Some(Overlay::Help {
                scroll: scroll.saturating_sub(1),
            }),
            Key::PageDown => Some(Overlay::Help {
                scroll: scroll + 10,
            }),
            Key::PageUp => Some(Overlay::Help {
                scroll: scroll.saturating_sub(10),
            }),
            _ => Some(Overlay::Help { scroll }),
        },
        Overlay::Palette {
            mut input,
            mut selected,
        } => {
            let entries = palette_entries(&input);
            match key {
                Key::Esc => None,
                Key::Enter => {
                    let typed = input.trim().to_owned();
                    let first = typed.split_whitespace().next().unwrap_or_default();
                    let known = ACTIONS.iter().any(|item| item.name == first)
                        || ARGUMENT_COMMANDS.iter().any(|(name, _)| *name == first);
                    let line = if known || entries.is_empty() {
                        typed
                    } else {
                        entries[selected.min(entries.len() - 1)].0.clone()
                    };
                    run_command(app, &line, effects);
                    app.overlay.take()
                }
                Key::Up => {
                    selected = selected.saturating_sub(1);
                    Some(Overlay::Palette { input, selected })
                }
                Key::Down | Key::Tab => {
                    selected = (selected + 1).min(entries.len().saturating_sub(1));
                    Some(Overlay::Palette { input, selected })
                }
                Key::Backspace => {
                    input.pop();
                    Some(Overlay::Palette { input, selected: 0 })
                }
                Key::Char(c) if input.chars().count() < 256 => {
                    input.push(c);
                    Some(Overlay::Palette { input, selected: 0 })
                }
                _ => Some(Overlay::Palette { input, selected }),
            }
        }
        Overlay::KeyInfo { post, scroll } => match key {
            Key::Esc | Key::Enter | Key::Char('q' | 'K') => None,
            _ => Some(Overlay::KeyInfo {
                post,
                scroll: overlay_scroll(key, scroll),
            }),
        },
        Overlay::Changes { scroll } => match key {
            Key::Esc | Key::Enter | Key::Char('q') => None,
            _ => Some(Overlay::Changes {
                scroll: overlay_scroll(key, scroll),
            }),
        },
        Overlay::Powers { scroll } => match key {
            Key::Esc | Key::Enter | Key::Char('q' | 'O') => None,
            _ => Some(Overlay::Powers {
                scroll: overlay_scroll(key, scroll),
            }),
        },
        Overlay::Links {
            post,
            mut selected,
            confirming,
        } => {
            let count = app
                .board()
                .and_then(|board| board.post(&post))
                .map_or(0, |found| found.links.len());
            match (key, confirming) {
                (Key::Esc | Key::Char('q'), true) => Some(Overlay::Links {
                    post,
                    selected,
                    confirming: false,
                }),
                (Key::Esc | Key::Char('q'), false) => None,
                (Key::Enter, false) => Some(Overlay::Links {
                    post,
                    selected,
                    confirming: true,
                }),
                (Key::Enter, true) => {
                    app.status = "The link was not opened. Copy the address shown if you choose \
                                  to visit it."
                        .to_owned();
                    None
                }
                (Key::Up | Key::Char('k'), false) => {
                    selected = selected.saturating_sub(1);
                    Some(Overlay::Links {
                        post,
                        selected,
                        confirming,
                    })
                }
                (Key::Down | Key::Char('j'), false) => {
                    selected = (selected + 1).min(count.saturating_sub(1));
                    Some(Overlay::Links {
                        post,
                        selected,
                        confirming,
                    })
                }
                _ => Some(Overlay::Links {
                    post,
                    selected,
                    confirming,
                }),
            }
        }
        Overlay::Themes { mut selected } => match key {
            Key::Esc | Key::Char('q') => {
                app.previewing = None;
                app.status = "Theme unchanged.".to_owned();
                None
            }
            Key::Enter => {
                app.previewing = None;
                let name = app.themes[selected].name.clone();
                run_command(app, &format!("theme {name}"), effects);
                None
            }
            Key::Char('b') => {
                app.previewing = None;
                let name = app.themes[selected].name.clone();
                run_command(app, &format!("board-theme {name}"), effects);
                None
            }
            Key::Up | Key::Char('k') | Key::Down | Key::Char('j') => {
                let last = app.themes.len().saturating_sub(1);
                selected = if matches!(key, Key::Up | Key::Char('k')) {
                    selected.saturating_sub(1)
                } else {
                    (selected + 1).min(last)
                };
                app.previewing = Some(selected);
                Some(Overlay::Themes { selected })
            }
            _ => Some(Overlay::Themes { selected }),
        },
        Overlay::Composer(composer) => composer_key(app, composer, key, effects),
        Overlay::Preview(preview) => preview_key(app, *preview, key, effects),
        Overlay::Prompt { mut input } => match key {
            Key::Esc => None,
            Key::Enter => {
                let query = input.trim().to_owned();
                if !query.is_empty() {
                    search(app, &query);
                }
                None
            }
            Key::Backspace => {
                input.pop();
                Some(Overlay::Prompt { input })
            }
            Key::Char(c) if input.chars().count() < 256 => {
                input.push(c);
                Some(Overlay::Prompt { input })
            }
            _ => Some(Overlay::Prompt { input }),
        },
        Overlay::Notice { title, lines } => match key {
            Key::Esc | Key::Enter | Key::Char('q') | Key::Char(' ') => None,
            _ => Some(Overlay::Notice { title, lines }),
        },
    };
}

fn composer_key(
    app: &mut App,
    mut composer: Composer,
    key: Key,
    effects: &mut Vec<Effect>,
) -> Option<Overlay> {
    if !matches!(key, Key::Char(_))
        && let Some(action @ (Action::NextBoard | Action::PreviousBoard)) = app.keymap.action(key)
    {
        // Switching boards closes the composer; the draft stays with its own board.
        app.overlay = Some(Overlay::Composer(composer));
        perform(app, action, effects);
        return app.overlay.take();
    }
    let editor = &mut composer.editor;
    match key {
        Key::Esc => {
            app.overlay = Some(Overlay::Composer(composer));
            remember_draft(app);
            app.overlay = None;
            app.store_dirty = false;
            effects.push(Effect::SaveStore);
            app.status = if app.board().is_some_and(|board| board.fictional_demo) {
                "Demo draft kept until exit. Nothing was sent."
            } else {
                "The draft is kept on this machine for this conversation. Nothing was sent."
            }
            .to_owned();
            return None;
        }
        Key::Ctrl('s') | Key::Ctrl('p') => {
            app.review.set((0, 0, 0));
            if editor.text().trim().is_empty() {
                app.status =
                    "There is no text to preview. Choosing not to post is fine.".to_owned();
                return Some(Overlay::Composer(composer));
            }
            app.overlay = Some(Overlay::Composer(composer.clone()));
            remember_draft(app);
            app.store_dirty = false;
            effects.push(Effect::SaveStore);
            effects.push(Effect::Command(Command::Preview {
                board: composer.board.clone(),
                input: composer.input(),
            }));
            return Some(Overlay::Preview(Box::new(Preview {
                composer,
                result: None,
                error: None,
                code: String::new(),
                sending: false,
            })));
        }
        Key::Ctrl('e') => {
            effects.push(Effect::ExternalEditor(editor.text()));
            return Some(Overlay::Composer(composer));
        }
        Key::Ctrl('z') => {
            if !editor.undo() {
                app.status = "Nothing to undo.".to_owned();
            }
        }
        Key::Enter => editor.insert('\n'),
        Key::Backspace => editor.backspace(),
        Key::Delete => editor.delete(),
        Key::Left => editor.left(),
        Key::Right => editor.right(),
        Key::Up => editor.up(),
        Key::Down => editor.down(),
        Key::Home => editor.home(),
        Key::End => editor.end(),
        Key::Char(c) => editor.insert(c),
        _ => return Some(Overlay::Composer(composer)),
    }
    app.overlay = Some(Overlay::Composer(composer));
    remember_draft(app);
    app.overlay.take()
}

fn preview_key(
    app: &mut App,
    mut preview: Preview,
    key: Key,
    effects: &mut Vec<Effect>,
) -> Option<Overlay> {
    if preview.sending {
        // Waiting for the board's answer; only Esc closes, and the answer still arrives.
        return match key {
            Key::Esc => {
                app.status = "The answer was not awaited here; check the board with G or refresh."
                    .to_owned();
                None
            }
            _ => Some(Overlay::Preview(Box::new(preview))),
        };
    }
    let (at, limit, page) = app.review.get();
    let next = match key {
        Key::Up => Some(at.saturating_sub(1)),
        Key::Down => Some((at + 1).min(limit)),
        Key::PageUp => Some(at.saturating_sub(page)),
        Key::PageDown => Some((at + page).min(limit)),
        Key::Home => Some(0),
        Key::End => Some(limit),
        _ => None,
    };
    if let Some(offset) = next {
        app.review.set((offset, limit, page));
        return Some(Overlay::Preview(Box::new(preview)));
    }
    match key {
        Key::Esc => Some(Overlay::Composer(preview.composer)),
        Key::Backspace => {
            preview.code.pop();
            Some(Overlay::Preview(Box::new(preview)))
        }
        Key::Enter if preview.result.is_some() && !preview.code.is_empty() && at == limit => {
            effects.push(Effect::Command(Command::Confirm {
                board: preview.composer.board.clone(),
                input: preview.composer.input(),
                code: preview.code.clone(),
            }));
            preview.sending = true;
            preview.error = None;
            Some(Overlay::Preview(Box::new(preview)))
        }
        Key::Char(c) if at == limit && c.is_ascii_alphanumeric() && preview.code.len() < 32 => {
            preview.code.push(c);
            Some(Overlay::Preview(Box::new(preview)))
        }
        _ => Some(Overlay::Preview(Box::new(preview))),
    }
}

/// Facts to show for one post in the key info view, in plain lines.
pub fn key_lines(board: &BoardView, post: &ViewPost) -> Vec<String> {
    let mut lines = Vec::new();
    match &post.key {
        Some(key) => {
            let text = |name: &str| key[name].as_str().unwrap_or("unknown").to_owned();
            lines.push(format!("Fingerprint: {}", text("fingerprint")));
            lines.push(format!("Key id:      {}", text("key_id")));
            lines.push(format!(
                "Handle:      \"{}\" (unverified, chosen by its author)",
                text("handle")
            ));
            lines.push(format!("Algorithm:   {}", text("algorithm")));
            lines.push(format!("First seen:  {}", text("first_seen")));
            lines.push("Expiry:      not published by this board".to_owned());
        }
        None => {
            lines.push(format!("Author: {}", post.author));
            lines.push(format!("Addressed to: {}", post.to.join(", ")));
            lines.push(format!("Readers: {}", board.who_can_read));
            lines.push(format!(
                "On {} the author is the principal the host recorded for the credential that \
                 sent it. There is no signature to check.",
                board.name
            ));
        }
    }
    lines.push(format!("Event: {}", post.shown_id));
    lines.push(format!(
        "Time: {}",
        if post.timestamp.is_empty() {
            &post.time
        } else {
            &post.timestamp
        }
    ));
    if post.warnings.is_empty() {
        lines.push("No warnings about this author.".to_owned());
    } else {
        lines.extend(post.warnings.iter().cloned());
    }
    lines.push(
        "A handle proves nothing. Compare the fingerprint with its holder through another \
         channel before trusting it."
            .to_owned(),
    );
    lines
}

/// Plain lines about each action, for the screen-reader guide.
pub fn parity_lines(keymap: &KeyMap) -> Vec<String> {
    let mut lines = vec![
        "agentciv-board screen-reader mode: the line commands below do what the full screen \
         does, without repainting the terminal."
            .to_owned(),
        String::new(),
    ];
    for item in ACTIONS {
        let keys = keymap.keys_for(item.action).join(" ");
        lines.push(format!(
            "{} ({}): {}",
            item.name,
            if keys.is_empty() {
                ":".to_owned() + item.name
            } else {
                keys
            },
            item.help
        ));
        lines.push(format!("  line: {}", item.line));
    }
    lines.push(String::new());
    lines.push("Run agentciv-board --help for every line command and option.".to_owned());
    lines
}

fn overlay_scroll(key: Key, scroll: usize) -> usize {
    match key {
        Key::Down | Key::Char('j') => scroll.saturating_add(1),
        Key::Up | Key::Char('k') => scroll.saturating_sub(1),
        Key::PageDown => scroll.saturating_add(6),
        Key::PageUp => scroll.saturating_sub(6),
        Key::Home => 0,
        _ => scroll,
    }
}
