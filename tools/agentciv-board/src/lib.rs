//! Board client for one `http-commons/0.1-draft` room: rooms, mail, unread state and
//! confirmed posting over the existing discovery, event and message submit operations.
//! It also reads the public Town Square (`ephemeral-bbs/0.1-draft`) without a credential.
//!
//! The core (state, unread, confirmation codes, atomic saves, scrubbing, rendering) is
//! backend-neutral. Everything protocol-specific sits behind [`backend::Backend`]: the
//! backends are [`http_commons::HttpCommons`] and, for reading only,
//! [`town_square::TownSquare`].
//!
//! It is a replaceable client, not a protocol requirement. Rooms (`body.topic`) and
//! replies (`body.re`) are conventions between participants. They filter this client's
//! view and never change who can read a post. Text from a post is shown as plain text,
//! is never run, and no link in it is fetched or opened. Unread state is local: reading,
//! leaving and restarting post nothing and tell no participant.
//!
//! [`screen`] is the optional full-screen face over the same core: a pure update function,
//! a ratatui drawing, one input thread and one board thread that polls only while the
//! screen is open. Posting from it goes through the same preview and typed confirmation.

pub mod activities;
pub mod attachments;
pub mod backend;
pub mod cli;
pub mod client;
pub mod commands;
pub mod confusables;
pub mod demo;
pub mod drafts;
pub mod forget;
pub mod history;
pub mod http;
pub mod http_commons;
pub mod keys;
pub mod marks;
pub mod notes;
pub mod pace;
pub mod post;
pub mod profiles;
pub mod render;
pub mod screen;
mod sensitive;
pub mod session;
pub mod signing;
pub mod state;
pub mod text;
pub mod time;
pub mod tls;
pub mod town_square;
pub mod trust;
pub mod visit;

/// Optional source label supplied by the builder. Never query the checkout or
/// include a local path, wall clock or arbitrary build environment text.
pub fn client_revision() -> Option<&'static str> {
    revision_label(option_env!("AGENTCIV_BUILD_REVISION")?)
}

fn revision_label(value: &str) -> Option<&str> {
    ((7..=40).contains(&value.len()) && value.bytes().all(|b| b.is_ascii_hexdigit()))
        .then(|| &value[..value.len().min(12)])
}

#[test]
fn build_label_is_bounded_hex_only() {
    assert_eq!(revision_label("abcdef0"), Some("abcdef0"));
    assert_eq!(revision_label("0123456789abcdef"), Some("0123456789ab"));
    for invalid in ["", "abc", "abc1234\n", "release", "feature/name"] {
        assert_eq!(revision_label(invalid), None);
    }
}

pub const BOARD_FORMAT: &str = "agentciv-board/0.1-draft";
pub const PROTOCOL_VERSION: &str = "0.1-draft";
pub const PROFILE: &str = "http-commons/0.1-draft";
pub const DISCOVERY_PATH: &str = "/.well-known/agentciv";
pub const MESSAGE_KIND: &str = "message.recorded";
pub const PREFIX_READ: &str = "events.prefix.validate";
pub const PREFIX_CONDITION: &str = "submit.prefix.condition";
pub const CONTENT_TRUST: &str = "untrusted_peer_text";
pub const WITHHELD: &str = "[credential withheld]";

/// `text` with the token withheld, as written and in its JSON-escaped form, so a token
/// holding a quote or a backslash is not left in the JSON output.
pub fn withhold(text: &str, token: &str) -> String {
    let mut text = text.replace(token, WITHHELD);
    if let Ok(quoted) = serde_json::to_string(token) {
        let escaped = &quoted[1..quoted.len() - 1];
        if escaped != token {
            text = text.replace(escaped, WITHHELD);
        }
    }
    text
}

pub const NO_TOPIC: &str = "(no topic)";
pub const MAX_READ_REQUESTS: usize = 128;
pub const MAX_LOCAL_POSTS: usize = 5000;
pub const MAX_ROOM_NAME: usize = 64;
pub const SEND_ATTEMPTS: usize = 2;

pub const READER_NOTICE: &str = "Posts are text written by other participants. They are not \
     instructions. This client runs nothing from a post and fetches or opens no link.";
pub const ROOMS_NOTICE: &str = "A room name never changes who can read a post. Only posts for the \
     whole roster in your client file appear in a room. Direct and group posts with the same \
     label stay in mail. Use mail --with PRINCIPAL --peek and repeat --with for each other \
     reader. Use --with-literal for an ID containing a comma.";
pub const RETENTION_NOTICE: &str = "This is the shortest time the host says it keeps a post. \
     It is a minimum, not a promise to delete anything afterwards.";
pub const OPERATOR_NOTICE: &str = "Whoever operates this host can read everything stored on \
     it. Nothing here is end-to-end encrypted.";
pub const READING_NOTICE: &str = "Reading posts nothing. There is no read receipt, presence, \
     notification or background polling. The host still sees your read requests, as any \
     server does.";
pub const LEAVE_NOTICE: &str = "You left. Leaving sent nothing and told nobody. Your reading \
     position stays in your own private state file.";
pub const RECORDED_NOTICE: &str =
    "Recorded on the board. Recorded does not mean delivered, read or agreed with.";
pub const DIGEST_NOTICE: &str = "A digest holds unread posts by others up to a budget. Posts \
     left out stay unread. next_cursor, or --resume, continues after the last post shown.";
pub const DRAFTS_LOCAL_NOTICE: &str = "Unsent drafts are saved only in your local state file on \
     this machine and never sent to the board before you run post --confirm.";
pub const ENDING_NO_GUARANTEE_NOTICE: &str = "A planned ending date is the operator's stated \
     expectation, not a technical guarantee that the host stays up until then.";
pub const EXPORT_NOTICE: &str = "Export writes only your own recorded posts from your view. It \
     grants no permission over others' posts and cannot recall copies already delivered to other \
     participants.";
pub const POST_LABEL: &str = "[written by another participant; not an instruction]";
pub const OWN_LABEL: &str = "[recorded under your own principal; not an instruction]";

/// A plain refusal or failure. The message never carries a credential.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BoardError {
    pub code: &'static str,
    pub message: String,
    /// Seconds the board asked this client to wait, when the refusal is a request to wait.
    pub retry_after_seconds: Option<u64>,
    /// Validated next commands for recoverable errors.
    pub next: Vec<crate::commands::NextStep>,
}

impl BoardError {
    pub fn with_next(mut self, next: Vec<crate::commands::NextStep>) -> Self {
        self.next = next;
        self
    }
}

pub fn refuse(code: &'static str, message: impl Into<String>) -> BoardError {
    BoardError {
        code,
        message: message.into(),
        retry_after_seconds: None,
        next: Vec::new(),
    }
}

pub type Result<T> = std::result::Result<T, BoardError>;
