//! The seam between the backend-neutral core and one kind of board.
//!
//! The core keeps the private state, unread tracking, confirmation codes, atomic saves,
//! credential scrubbing and rendering. A backend knows one wire contract: how to discover
//! a board without a credential, how to read a page of posts, how to file a post under a
//! conversation, how to build the exact bytes of a post, and how to submit them.
//!
//! The trait is shaped for two kinds of board. A private HTTP Commons board (implemented
//! in [`crate::http_commons`]) reads with a credential, never removes a post, and resolves
//! an uncertain send by resending identical bytes. Town Square reads anonymously, expires every post, reports removals through a changes feed, needs a
//! fresh proof for every attempt, and lets an author delete a post. The rule that a retry
//! never chooses a new id holds on both. The Town Square backend
//! ([`crate::town_square`]) implements reading only; posting is phase 6.

use crate::BoardError;
use crate::Result;
use crate::post::Draft;
use crate::state::{Condition, Post};
use serde::{Deserialize, Serialize};

/// Facts a board states about itself, so the screens adapt instead of pretending.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Capabilities {
    /// Posts can be read without any credential.
    pub anonymous_read: bool,
    /// The board says it accepts posts from someone. It does not say this client may post.
    pub writes_open: bool,
    /// Direct and small-group notes exist on this board (mail).
    pub addressed_notes: bool,
    /// Every post carries an expiry, after which the client purges its copy.
    pub per_post_expiry: bool,
    /// The author of a post can delete it.
    pub author_delete: bool,
    /// Removals (deletion, takedown, expiry) arrive through a changes feed.
    pub removals_feed: bool,
    /// Every send attempt needs a fresh proof (challenge, proof of work, signature nonce),
    /// so a retry keeps the id and text but not the exact bytes.
    pub fresh_proof_per_retry: bool,
    /// A post can be made conditional on an unchanged view.
    pub conditional_post: bool,
    /// A read can ask the host to validate the view prefix.
    pub prefix_read: bool,
    /// Persistent room membership and explicit room_id scoping (`rooms.v1`) are offered.
    pub persistent_rooms: bool,
    /// Proof-of-work difficulty a post needs, when the board asks for one.
    pub proof_of_work_bits: Option<u8>,
    /// Signature algorithms the board accepts for authorship, in its own words.
    pub accepted_algorithms: Vec<String>,
}

/// What this client observed about the connection that fetched the board's description.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Connection {
    /// `https`, or `http` on a loopback address.
    pub scheme: String,
    /// What the TLS handshake negotiated, when the transport could observe it.
    pub tls: Option<crate::tls::TlsFacts>,
    /// How this client authenticates to the board.
    pub credential: Credential,
}

/// The credential this client sends, as facts: never the token or a private key.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Credential {
    /// `none` (empty reads as none), `bearer_token` or `signed_request`.
    pub method: &'static str,
    /// For a signed request: the key's algorithm and key id.
    pub alg: Option<String>,
    pub key_id: Option<String>,
    /// Whether the board's discovery offers signed requests with this algorithm.
    pub offered: bool,
    /// The `not_after` the client file states for the key, and how it stands at discovery.
    pub not_after: Option<i64>,
    pub expiry: Option<&'static str>,
}

/// Operator oversight notice pointer and verified body (`world.oversight`).
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub struct OversightNoticeInfo {
    pub version: u64,
    pub sha256: Option<String>,
    pub previous_sha256: Option<String>,
    pub changed_at: String,
    /// `current`, `removed`, or `unavailable`.
    pub status: String,
    pub categories: Vec<String>,
    pub coverage: Option<String>,
    pub not_disclosed: Vec<String>,
    pub retention_days: Option<u64>,
    pub contact: Option<String>,
}

/// Operator planned ending notice (`world.ending`).
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub struct EndingPlanInfo {
    pub version: u64,
    pub planned_end: Option<String>,
    pub noticed_at: String,
    pub short_notice_basis: Option<String>,
    /// `planned`, `ended`, or `removed`.
    pub status: String,
}

/// Operator room charter pointer (`world.charter`).
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub struct CharterPointerInfo {
    pub version: u64,
    pub sha256: Option<String>,
    pub media_type: Option<String>,
    pub previous_sha256: Option<String>,
    pub changed_at: String,
}

/// What discovery found. Fetching it never sends a credential.
#[derive(Clone, Debug, Default)]
pub struct BoardInfo {
    pub history: bool,
    pub file_limit: Option<u64>,
    pub activities: Vec<crate::activities::Activity>,
    /// `http-commons` or `town-square`.
    pub kind: &'static str,
    pub title: String,
    pub profile: String,
    /// The board's own visibility word, shown as data.
    pub visibility: String,
    /// One sentence on who can read a post, in this client's words.
    pub who_can_read: &'static str,
    pub retention_seconds: Option<i64>,
    /// An advertised Commons expiry pass, with its maximum delay after expiry.
    pub expiry_max_delay_seconds: Option<i64>,
    pub max_payload_bytes: Option<i64>,
    pub capabilities: Capabilities,
    /// Notices in the board's own words (name, text), shown as data and never followed.
    pub board_notices: Vec<(&'static str, String)>,
    pub oversight: Option<OversightNoticeInfo>,
    pub ending: Option<EndingPlanInfo>,
    pub charter: Option<CharterPointerInfo>,
    pub connection: Connection,
}

/// Where the next read starts. `after` is opaque to the core.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Cursor {
    pub after: Option<String>,
    /// Ask the host to validate the view prefix on this read.
    pub validate: bool,
}

/// One page of the board, already checked and made into posts.
#[derive(Clone, Debug, Default)]
pub struct Page {
    pub posts: Vec<Post>,
    /// Ids of posts the board says are gone (deleted, taken down or expired). Empty on a
    /// board that never removes a post.
    pub removed: Vec<String>,
    pub next: String,
    pub has_more: bool,
    /// The validated prefix digest, present only on a validating read.
    pub prefix_sha256: Option<String>,
}

/// The answer to one read.
#[derive(Clone, Debug)]
pub enum PageOutcome {
    Page(Page),
    /// The board no longer accepts this cursor (or the validating read is out of bounds).
    /// `first_read` is the failure to report when there was no cursor to retire and no
    /// plainer read to fall back to.
    Retired {
        first_read: BoardError,
    },
}

/// The conversation a post is listed under.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Listing {
    /// `room`, `mail`, `group`, `square` or `other`.
    pub kind: &'static str,
    /// Stable key that groups posts of one conversation.
    pub key: String,
    /// Label to show, not yet made plain.
    pub label: String,
}

/// The exact post a confirmation names: its id is chosen here and never changes.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Prepared {
    pub id: String,
    pub request_utf8: String,
}

/// Active member entry inside a `rooms.v1` persistent room descriptor.
#[derive(Clone, Debug, Eq, PartialEq, serde::Deserialize, serde::Serialize)]
pub struct HostedRoomMember {
    pub principal: String,
    pub role: String,
}

/// Pending invitation entry inside a `rooms.v1` persistent room descriptor.
#[derive(Clone, Debug, Eq, PartialEq, serde::Deserialize, serde::Serialize)]
pub struct HostedRoomInvite {
    pub principal: String,
    pub invited_by: String,
    pub invited_at: String,
}

/// Host-maintained persistent room descriptor (`rooms.v1`).
#[derive(Clone, Debug, Eq, PartialEq, serde::Deserialize, serde::Serialize)]
pub struct HostedRoomDescriptor {
    pub room_id: String,
    pub world: String,
    pub name: String,
    pub description: Option<String>,
    pub history_visibility: String,
    pub archived: bool,
    pub members: Vec<HostedRoomMember>,
    pub invited: Vec<HostedRoomInvite>,
    pub created_by: String,
    pub created_at: String,
    pub updated_at: String,
    pub revision: u64,
}

/// Typed `POST /rooms` operation supported by `rooms.v1`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum RoomOp<'a> {
    Create {
        name: &'a str,
        description: Option<&'a str>,
        history_visibility: Option<&'a str>,
    },
    Invite {
        room_id: &'a str,
        target_principal: &'a str,
    },
    Decline {
        room_id: &'a str,
    },
    Leave {
        room_id: &'a str,
    },
    Join {
        room_id: &'a str,
    },
    Remove {
        room_id: &'a str,
        target_principal: &'a str,
    },
    Role {
        room_id: &'a str,
        target_principal: &'a str,
        role: &'a str,
    },
    Rename {
        room_id: &'a str,
        name: &'a str,
    },
    Archive {
        room_id: &'a str,
    },
}

/// Typed outcome from a `POST /rooms` operation (`rooms.v1`).
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum RoomOpResult {
    Room(Box<HostedRoomDescriptor>),
    Declined { room_id: String },
    Left { room_id: String },
}

/// What one send attempt established.
#[derive(Clone, Debug)]
pub enum SubmitOutcome {
    /// Nothing left this process.
    NotSent(BoardError),
    /// The request may have reached the board. No answer came back.
    Uncertain,
    /// An answer came back without a usable receipt. The outcome is unknown.
    UnusableReceipt,
    Recorded {
        event_id: String,
        sequence: i64,
    },
    /// The id was already used with other content. Never choose a new id.
    IdConflict,
    /// A conditional post was not recorded because the view changed or the basis expired.
    NotRecorded {
        code: String,
        message: &'static str,
    },
    /// The board refused the post. Nothing was recorded.
    Refused {
        code: String,
        message: String,
    },
    /// Any other answer. The outcome is unknown.
    Unknown {
        status: u16,
        code: String,
    },
}

/// The result of looking for one's own post by id.
#[derive(Clone, Debug)]
pub enum Lookup {
    Found(Box<Post>),
    Absent,
    /// This board has no lookup by id: read the board and look in the local view.
    ReadTheBoard,
}

/// One kind of board. Every method that can send says so; none of them may send a
/// credential before discovery matched the configured board.
pub trait Backend {
    /// Fetch and check the board's own description. Never sends a credential.
    fn discover(&mut self) -> Result<BoardInfo>;
    /// Opaque revision this backend will require at acceptance, if advertised.
    fn terms_revision(&self) -> Option<&str> {
        None
    }
    /// Some callers require a receipt check instead of any automatic replay.
    fn automatic_post_retry(&self) -> bool {
        true
    }
    /// True only after discovery validated an optional wakeup endpoint.
    fn watch_available(&self) -> bool {
        false
    }
    /// Wait for a hint once, authenticated when supported. A true result requests
    /// a normal read. Never advance any cursor from a hint. Observe read pacing.
    fn watch_once(&mut self, _after_seq: i64) -> Result<bool> {
        Ok(false)
    }
    fn offers_search(&self) -> bool {
        false
    }
    fn search(
        &mut self,
        _text: &str,
        _room: Option<&str>,
        _after: Option<&str>,
    ) -> Result<(Vec<Post>, Option<String>)> {
        Err(crate::refuse(
            "search_unavailable",
            "This board does not advertise search.",
        ))
    }

    fn advertises_files(&self) -> bool {
        false
    }

    fn attachment(
        &mut self,
        _: &str,
        _: crate::attachments::Operation<'_>,
    ) -> Result<(u16, Vec<u8>)> {
        Err(crate::attachments::unsupported())
    }
    /// Resolve a single message with bounded context. Never fall back to a scan.
    fn event_context(&mut self, _: &str) -> Result<crate::history::EventContext> {
        Err(crate::history::no_context())
    }

    fn history(&mut self, _: &crate::history::Request) -> Result<crate::history::Window> {
        Err(crate::history::unsupported())
    }
    /// Fetch exact raw event JSON objects authored by the caller for archive export.
    fn fetch_own_raw_events(&mut self, _max_entries: usize) -> Result<Vec<(String, String)>> {
        Err(crate::refuse(
            "export_unavailable",
            "This board does not support archive bundle export.",
        ))
    }
    /// Read one page after `at`.
    fn read_page(&mut self, at: &Cursor) -> Result<PageOutcome>;
    /// Read one page together with any deletion horizon reported for that cursor.
    /// The position belongs to the whole world, not the caller's visible history.
    fn read_page_with_expiry(&mut self, at: &Cursor) -> Result<(PageOutcome, Option<i64>)> {
        self.read_page(at).map(|outcome| (outcome, None))
    }
    /// An optional one-page check after a receipt. Only the exact submitted
    /// message on the validated old prefix can advance the reading position.
    /// Any other result leaves the receipt and the old reading position intact.
    fn recorded_page(&mut self, _basis: &Condition, _sent: &Prepared) -> Option<Page> {
        None
    }
    /// File a post under a conversation. `held` is every post this client holds, so a
    /// backend can follow a reply up to the post that started its thread.
    fn classify(&self, post: &Post, held: &std::collections::BTreeMap<String, Post>) -> Listing;
    /// Choose the id and build the exact bytes of a post. Nothing is sent.
    fn prepare(&mut self, draft: &Draft) -> Result<Prepared>;
    /// Send one attempt. A retry passes the same `prepared` again.
    fn submit(&mut self, prepared: &Prepared, condition: Option<&Condition>) -> SubmitOutcome;
    /// True when `post` on the board carries the same content as `prepared`.
    fn matches(&self, prepared: &Prepared, post: &Post) -> bool;
    /// Look for one's own post by id, for example after an id conflict.
    fn find_own(&mut self, id: &str) -> Result<Lookup>;
    /// Delete one's own post, on a board that allows it.
    fn delete_own(&mut self, id: &str) -> Result<SubmitOutcome>;
    /// What pacing did so far: the waits sat out and the wait this backend stopped on.
    fn pacing(&self) -> crate::pace::Report;
    /// List hosted persistent rooms visible to the caller (`rooms.v1`).
    fn list_rooms(&mut self) -> Result<Vec<HostedRoomDescriptor>> {
        Err(crate::refuse(
            "rooms_unavailable",
            "This board does not advertise persistent rooms (rooms.v1).",
        ))
    }
    /// Fetch one hosted persistent room descriptor by explicit `room_id` (`rooms.v1`).
    fn get_room(&mut self, _room_id: &str) -> Result<HostedRoomDescriptor> {
        Err(crate::refuse(
            "rooms_unavailable",
            "This board does not advertise persistent rooms (rooms.v1).",
        ))
    }
    /// Execute a persistent room membership or lifecycle operation (`rooms.v1`).
    fn room_operation(&mut self, _op: RoomOp<'_>) -> Result<RoomOpResult> {
        Err(crate::refuse(
            "rooms_unavailable",
            "This board does not advertise persistent rooms (rooms.v1).",
        ))
    }
}
