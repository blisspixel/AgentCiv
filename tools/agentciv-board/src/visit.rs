//! One bounded HTTP Commons visit. The caller supplies a checked grant and a trusted
//! transport. This module has no state directory, outbox or posting interface.
//!
//! ```no_run
//! use agentciv_board::{client::ClientFile, http::HttpWire, visit::{Failure, Visit}};
//!
//! fn look(client: ClientFile) -> Result<(), Failure> {
//!     let wire = HttpWire::default();
//!     let mut visit = Visit::open("https://board.example", "civ:garden", client, &wire)?;
//!     let first = visit.next_page()?;
//!     // Dropping the visit here is fine even if more pages were available.
//!     println!("{:?}", visit.receipt());
//!     Ok(())
//! }
//! ```
//!
//! ```compile_fail
//! use agentciv_board::{backend::{Backend, Prepared}, visit::Visit};
//! fn write(visit: &mut Visit<'_>, draft: &Prepared) {
//!     visit.submit(draft, None);
//! }
//! ```

use crate::backend::{Backend, Cursor, Page, PageOutcome};
use crate::client::{ClientFile, checked_url};
use crate::http::Wire;
use crate::http_commons::HttpCommons;
use crate::state::Post;
use crate::text::{Cleaned, clean_line, sanitize};
use crate::{BoardError, MESSAGE_KIND, PROTOCOL_VERSION};
use serde::Serialize;
use serde_json::Value;
use std::collections::BTreeSet;

/// Caller-controlled page turns are also bounded in aggregate.
pub const MAX_PAGES: usize = 10;
pub const MAX_EVENTS: usize = 1000;
const MAX_ID_BYTES: usize = 1024 * 1024;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Failure {
    Binding,
    Transport,
    Discovery,
    Authentication,
    Forbidden,
    RateLimited,
    CursorCapacity,
    PositionLost,
    InvalidPage,
    Limit,
    ReadFailed,
}

impl Failure {
    fn from_error(error: BoardError, otherwise: Self) -> Self {
        match error.code {
            "host_unreachable"
            | "pq_tls_unavailable"
            | "tls_failed"
            | "certificate_not_trusted" => Self::Transport,
            "authentication_required"
            | "key_unavailable"
            | "signing_not_offered"
            | "key_expired"
            | "signing_failed" => Self::Authentication,
            "forbidden" => Self::Forbidden,
            "rate_limited" => Self::RateLimited,
            "cursor_capacity" => Self::CursorCapacity,
            "visit_limit" => Self::Limit,
            "world_mismatch" | "endpoint_origin_mismatch" | "canonical_origin_mismatch" => {
                Self::Binding
            }
            "invalid_page" => Self::InvalidPage,
            _ => otherwise,
        }
    }
}

/// Only successful whole pages count. Reaching the end describes that particular
/// authorized view. It establishes neither complete history nor permission to write.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize)]
pub struct Receipt {
    pub pages: usize,
    pub events: usize,
    pub reached_end: bool,
    pub failure: Option<Failure>,
}

/// Describes the named audience. The host's visibility rules can be broader.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Audience {
    AllListed,
    Direct,
    Group,
    SelfOnly,
    NotAddressed,
    OtherRecord,
}

/// The projected record has the original strings, including terminal controls.
/// Keep these as data. Only display sanitized text and escaped identifiers.
pub struct Entry {
    pub record: Post,
    pub audience: Audience,
}

impl Entry {
    pub fn display_text(&self) -> Option<Cleaned> {
        self.record.text.as_deref().map(sanitize)
    }
}

fn audience(post: &Post, client: &ClientFile) -> Audience {
    if !post.is_message() {
        return Audience::OtherRecord;
    }
    let mut names: BTreeSet<_> = post.to.iter().collect();
    names.insert(&post.author);
    if !names.contains(&client.principal) {
        Audience::NotAddressed
    } else if client.roster_known() && names == client.members.iter().collect() {
        Audience::AllListed
    } else {
        match names.len() {
            1 => Audience::SelfOnly,
            2 => Audience::Direct,
            _ => Audience::Group,
        }
    }
}

/// Drop to leave. The caller owns returned pages. The visit holds only the
/// connection, credential, current position and bounded replay checks.
pub struct Visit<'a> {
    board: HttpCommons<'a>,
    position: Cursor,
    cursors: BTreeSet<String>,
    ids: BTreeSet<String>,
    id_bytes: usize,
    sequence: Option<i64>,
    receipt: Receipt,
}

impl<'a> Visit<'a> {
    /// Supply the expected canonical origin and world independently of the
    /// private client. Use a grant returned by parse_client or load_client.
    /// Only unauthenticated discovery runs here.
    pub fn open(
        origin: &str,
        world: &str,
        grant: ClientFile,
        wire: &'a dyn Wire,
    ) -> Result<Self, Failure> {
        if origin != grant.origin
            || world != grant.world
            || !clean_line(world, 1024)
            || !clean_line(&grant.principal, 1024)
            || !checked_url(origin).is_some_and(|url| url.origin().ascii_serialization() == origin)
        {
            return Err(Failure::Binding);
        }
        let valid_grant = if grant.key_file.is_some() {
            grant.token.is_empty() && grant.signing_key.is_some()
        } else {
            clean_line(&grant.token, 4096)
                && !grant.token.chars().any(char::is_whitespace)
                && grant.signing_key.is_none()
                && grant.key_not_after.is_none()
        };
        if !valid_grant {
            return Err(Failure::Authentication);
        }
        let mut board = HttpCommons::for_visit(grant, wire);
        let info = board
            .discover()
            .map_err(|err| Failure::from_error(err, Failure::Discovery))?;
        Ok(Self {
            board,
            position: Cursor {
                after: None,
                validate: info.capabilities.prefix_read,
            },
            cursors: BTreeSet::new(),
            ids: BTreeSet::new(),
            id_bytes: 0,
            sequence: None,
            receipt: Receipt::default(),
        })
    }

    /// The supplied roster only. No list is inferred from posts or discovery.
    pub fn roster(&self) -> Option<&[String]> {
        let client = self.board.visitor();
        client.roster_known().then_some(&client.members)
    }

    pub fn receipt(&self) -> Receipt {
        self.receipt
    }

    /// Fetch at most one page. No waits, retries, restarts or automatic paging.
    /// A failed visit stays failed. After the final page, return None locally.
    pub fn next_page(&mut self) -> Result<Option<Vec<Entry>>, Failure> {
        if let Some(error) = self.receipt.failure {
            return Err(error);
        }
        if self.receipt.reached_end {
            return Ok(None);
        }
        match self.fetch() {
            Ok(entries) => Ok(Some(entries)),
            Err(error) => {
                self.receipt.failure = Some(error);
                Err(error)
            }
        }
    }

    fn fetch(&mut self) -> Result<Vec<Entry>, Failure> {
        if self.receipt.pages >= MAX_PAGES || self.receipt.events >= MAX_EVENTS {
            return Err(Failure::Limit);
        }
        let page = self
            .board
            .read_page(&self.position)
            .map_err(|err| Failure::from_error(err, Failure::ReadFailed))?;
        match page {
            PageOutcome::Retired { .. } => Err(Failure::PositionLost),
            PageOutcome::Page(page) => self.accept(page),
        }
    }

    fn accept(&mut self, page: Page) -> Result<Vec<Entry>, Failure> {
        if page.posts.len() > MAX_EVENTS - self.receipt.events || page.next.len() > 2048 {
            return Err(Failure::Limit);
        }
        if !self.cursors.insert(page.next.clone()) {
            return Err(Failure::InvalidPage);
        }
        // On any failure the visit is terminal. Never deliver a partial page.
        for post in &page.posts {
            self.id_bytes += post.event_id.len();
            if self.id_bytes > MAX_ID_BYTES {
                return Err(Failure::Limit);
            }
            if self.sequence.is_some_and(|last| post.sequence <= last)
                || !self.ids.insert(post.event_id.clone())
            {
                return Err(Failure::InvalidPage);
            }
            self.sequence = Some(post.sequence);
        }
        self.position.after = Some(page.next);
        self.receipt.pages += 1;
        self.receipt.events += page.posts.len();
        self.receipt.reached_end = !page.has_more;
        Ok(page
            .posts
            .into_iter()
            .map(|record| Entry {
                audience: audience(&record, self.board.visitor()),
                record,
            })
            .collect())
    }
}

// The ordinary mailbox can display a placeholder for imperfect records. A
// temporary visitor must not mistake a truncated audience or scrubbed text
// for the original. Reject credential echoes instead of returning a substitute.
pub(crate) fn valid_page(page: &Value, events: &[Value], client: &ClientFile) -> bool {
    let safe = |s: &str| client.token.is_empty() || !s.contains(&client.token);
    let named = |v: &Value| v.as_str().is_some_and(|s| !s.is_empty() && safe(s));
    if page["type"] != "event_page"
        || page["protocol_version"] != PROTOCOL_VERSION
        || !page["has_more"].is_boolean()
        || !named(&page["next_cursor"])
    {
        return false;
    }
    valid_events(events, client)
}

pub(crate) fn valid_events(events: &[Value], client: &ClientFile) -> bool {
    let safe = |s: &str| client.token.is_empty() || !s.contains(&client.token);
    let named = |v: &Value| v.as_str().is_some_and(|s| !s.is_empty() && safe(s));
    let optional = |v: &Value| v.is_null() || v.as_str().is_some_and(safe);
    events.iter().all(|event| {
        if event["type"] != "event"
            || event["protocol_version"] != PROTOCOL_VERSION
            || !named(&event["id"])
            || !named(&event["kind"])
            || !named(&event["timestamp"])
            || !event["sequence"]
                .as_i64()
                .is_some_and(|n| (0..=9_007_199_254_740_991).contains(&n))
            || !event["body"].is_object()
            || !optional(&event["actor"])
        {
            return false;
        }
        if event["kind"] != MESSAGE_KIND {
            return true;
        }
        let message = &event["body"]["message"];
        let Some(recipients) = message["to"].as_array() else {
            return false;
        };
        let mut unique = BTreeSet::new();
        message["type"] == "message"
            && message["protocol_version"] == PROTOCOL_VERSION
            && message["world"] == client.world
            && named(&message["id"])
            && named(&message["from"])
            && (event["actor"].is_null() || event["actor"] == message["from"])
            && !recipients.is_empty()
            && recipients
                .iter()
                .all(|item| named(item) && unique.insert(item.as_str()))
            && message["body"].is_object()
            && ["topic", "re", "text"]
                .iter()
                .all(|key| optional(&message["body"][key]))
    })
}
