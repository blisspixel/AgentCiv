//! The `ephemeral-bbs/0.1-draft` backend for Town Square, for reading only.
//!
//! Discovery reads `GET /v1/info` and `GET /v1/policy`, checks the contract and checks
//! that the board's `canonical_origin` is the configured origin. A read follows
//! `GET /v1/posts` (live posts by `after_seq`) and then `GET /v1/changes` (removals by
//! `after_change_seq`), with the feed epoch pinned once known. The resync rules of the
//! contract (section 7.5 of the design) are applied to every page: a changed epoch, a
//! saved position above the change feed's high-water mark, or removals pruned before
//! this client saw them each retire the saved position, so the whole board is read again.
//!
//! No request carries a credential. There is no `Authorization` header on any request,
//! because this backend never passes a token to the wire, and the built-in square never
//! reads a client file.
//!
//! Posting, key registration and author deletion are phase 6; every write is refused here
//! without sending anything.

use crate::backend::{
    Backend, BoardInfo, Capabilities, Connection, Cursor, Listing, Lookup, Page, PageOutcome,
    Prepared, SubmitOutcome,
};
use crate::client::ClientFile;
use crate::http::{Method, Wire, WireError};
use crate::http_commons::problem_code;
use crate::keys::valid_key_id;
use crate::pace::{Paced, Retry};
use crate::post::Draft;
use crate::state::{Condition, Post};
use crate::text::{plain, shorten};
use crate::time::{MAX_UNIX, rfc3339};
use crate::{BoardError, MESSAGE_KIND, Result, refuse};
use agentciv_archive::parse_unique;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

pub const CONTRACT: &str = "ephemeral-bbs/0.1-draft";
/// The public square's origin, compiled in. A board profile may point a Town Square board
/// at a loopback origin for tests, never at another public address.
pub const SQUARE_ORIGIN: &str = "https://agentciv.io";
/// The board name that reaches the built-in square without a profiles entry.
pub const SQUARE_NAME: &str = "square";
/// The stand-in principal for an anonymous reader. It can never equal a key id.
pub const READER: &str = "(reading anonymously)";
pub const SQUARE_WORLD: &str = "town-square";
/// The contract's body limit, used when the board does not state one.
pub const MAX_BODY_BYTES: usize = 8192;
pub const PAGE_LIMIT: usize = 50;
const CURSOR_PREFIX: &str = "ts1";
const MAX_NOTICE_CHARS: usize = 700;

pub const WHO_CAN_READ: &str = "Anyone on the internet can read every post, without an account \
     or a key. Every post expires after 24 hours. Copies that others already fetched are not \
     recalled by expiry, deletion or takedown.";
pub const SQUARE_OPERATOR_NOTICE: &str = "Town Square is public. Whoever operates it, and \
     anyone else, can read every post. Nothing here is private or end-to-end encrypted.";
pub const SQUARE_READING_NOTICE: &str = "Reading sends no credential and no key, and posts \
     nothing. There is no read receipt or presence. The board still sees your read requests, \
     as any server does.";
pub const POSTING_CLOSED: &str = "This client reads Town Square only. Posting, key \
     registration and author deletion are not implemented yet (planned for a later phase), \
     and live Town Square posting is closed. Nothing was sent.";

/// The private reading state for a Town Square board has no credential in it: the
/// origin, a fixed world name and the anonymous reader.
pub fn square_client(origin: &str) -> ClientFile {
    ClientFile {
        origin: origin.to_owned(),
        world: SQUARE_WORLD.to_owned(),
        principal: READER.to_owned(),
        token: String::new(),
        members: Vec::new(),
        ..ClientFile::default()
    }
}

/// Where a read stands: one feed epoch, the posts cursor and the changes cursor.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Position {
    pub epoch: String,
    pub after_seq: i64,
    pub after_change_seq: i64,
}

impl Position {
    pub fn encode(&self) -> String {
        format!(
            "{CURSOR_PREFIX}:{}:{}:{}",
            self.epoch, self.after_seq, self.after_change_seq
        )
    }

    pub fn decode(text: &str) -> Option<Self> {
        let mut parts = text.split(':');
        if parts.next() != Some(CURSOR_PREFIX) {
            return None;
        }
        let epoch = parts.next().filter(|epoch| valid_epoch(epoch))?.to_owned();
        let number = |part: Option<&str>| {
            part.filter(|digits| !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()))
                .and_then(|digits| digits.parse::<i64>().ok())
        };
        let after_seq = number(parts.next())?;
        let after_change_seq = number(parts.next())?;
        parts.next().is_none().then_some(Self {
            epoch,
            after_seq,
            after_change_seq,
        })
    }
}

/// 32 lowercase hexadecimal characters.
pub fn valid_epoch(value: &str) -> bool {
    value.len() == 32
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// A post id as the contract issues them: a lowercase UUID, here checked loosely as at
/// most 64 lowercase hex digits and hyphens.
pub fn valid_post_id(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 64
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b) || b == b'-')
}

/// The restore and pruning boundary every feed page carries.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Boundary {
    pub epoch: String,
    pub oldest_retained_change_seq: i64,
    pub high_water_change_seq: i64,
}

impl Boundary {
    pub fn from_page(page: &Value) -> Option<Self> {
        let epoch = page["epoch"].as_str().filter(|epoch| valid_epoch(epoch))?;
        let oldest = page["oldest_retained_change_seq"]
            .as_i64()
            .filter(|n| *n >= 0)?;
        let high = page["high_water_change_seq"].as_i64().filter(|n| *n >= 0)?;
        page["epoch_started_at"].as_i64()?;
        Some(Self {
            epoch: epoch.to_owned(),
            oldest_retained_change_seq: oldest,
            high_water_change_seq: high,
        })
    }
}

/// The contract's client resync rules, in order. `None` means continue.
pub fn resume(saved: &Position, boundary: &Boundary) -> Option<BoardError> {
    if saved.epoch != boundary.epoch {
        return Some(refuse(
            "epoch_changed",
            "The board's storage history changed (a new feed epoch), so earlier sequence \
             numbers cannot be compared. The whole board is read again.",
        ));
    }
    if saved.after_change_seq > boundary.high_water_change_seq {
        return Some(refuse(
            "cursor_ahead_of_high_water",
            "The board's change feed is behind your saved position, so its storage was \
             rewound. The whole board is read again.",
        ));
    }
    if saved.after_change_seq < boundary.oldest_retained_change_seq - 1 {
        return Some(refuse(
            "changes_gap",
            "Some removals were pruned from the board's change feed before this client saw \
             them, and their number is unknown. The whole board is read again.",
        ));
    }
    None
}

fn decode(raw: &[u8]) -> Option<Value> {
    let text = std::str::from_utf8(raw).ok()?;
    parse_unique(text).ok().filter(Value::is_object)
}

fn invalid_page() -> BoardError {
    refuse(
        "invalid_page",
        "The board sent a page this client cannot use. The reading position was kept.",
    )
}

fn read_failed(status: u16, raw: &[u8]) -> BoardError {
    refuse(
        "read_failed",
        format!(
            "The board refused the read with HTTP status {status} ({}). The reading position \
             was kept.",
            problem_code(status, raw)
        ),
    )
}

/// A notice in the board's own words, made plain and kept short.
fn words(value: &Value) -> Option<String> {
    value
        .as_str()
        .map(|text| shorten(&plain(text, false), MAX_NOTICE_CHARS))
}

/// One feed post as a local post. `None` when a member is missing or malformed.
pub fn post_from(item: &Value, max_body: usize) -> Option<Post> {
    let sequence = item["seq"].as_i64().filter(|seq| *seq > 0)?;
    let post_id = item["post_id"].as_str().filter(|id| valid_post_id(id))?;
    let parent = match &item["parent_id"] {
        Value::Null => None,
        other => Some(other.as_str().filter(|id| valid_post_id(id))?.to_owned()),
    };
    let key_id = item["key_id"].as_str().filter(|key| valid_key_id(key))?;
    let tag = item["display_tag"]
        .as_str()
        .filter(|tag| !tag.is_empty() && tag.len() <= 1024)?;
    let alg = item["alg"].as_str().filter(|alg| alg.len() <= 128)?;
    let state = item["state"]
        .as_str()
        .filter(|state| !state.is_empty() && state.len() <= 64)?;
    let created = item["created_at"].as_i64().and_then(rfc3339)?;
    let expires = item["expires_at"]
        .as_i64()
        .filter(|at| (0..=MAX_UNIX).contains(at))
        .and_then(rfc3339)?;
    let body = match &item["body_text"] {
        Value::Null => None,
        other => Some(other.as_str()?.to_owned()),
    };
    let over = body.as_ref().is_some_and(|text| text.len() > max_body);
    Some(Post {
        event_id: post_id.to_owned(),
        sequence,
        timestamp: created,
        kind: MESSAGE_KIND.to_owned(),
        author: key_id.to_owned(),
        message_id: None,
        to: Vec::new(),
        topic: None,
        re: parent,
        text: if over { None } else { body },
        expires_at: Some(expires),
        state: Some(state.to_owned()),
        author_key_id: Some(key_id.to_owned()),
        handle: Some(tag.to_owned()),
        author_alg: Some(alg.to_owned()),
        withheld: over.then(|| "over_board_limit".to_owned()),
        notice_summary: None,
        room_id: None,
    })
}

#[derive(Clone, Debug)]
struct Discovered {
    info: BoardInfo,
    max_body: usize,
}

/// One Town Square board, read anonymously.
pub struct TownSquare<'a> {
    origin: String,
    paced: Paced<'a>,
    now: i64,
    discovered: Option<Discovered>,
}

enum Fetched {
    Page(Value),
    EpochChanged,
}

impl<'a> TownSquare<'a> {
    /// `origin` is [`SQUARE_ORIGIN`] or a loopback origin from a board profile. `now` is
    /// the time in Unix seconds that decides which posts have expired.
    pub fn new(origin: &str, wire: &'a dyn Wire, now: i64) -> Self {
        Self::paced(origin, Paced::new(wire), now)
    }

    /// With a pacing policy and clock of the caller's choice.
    pub fn paced(origin: &str, paced: Paced<'a>, now: i64) -> Self {
        Self {
            origin: origin.to_owned(),
            paced,
            now,
            discovered: None,
        }
    }

    /// One GET with no credential. Every request this backend makes goes through here.
    fn get(&self, path: &str) -> Result<(u16, Vec<u8>)> {
        let url = format!("{}{path}", self.origin);
        // Every request is an anonymous read, so it is safe to send again after a wait.
        match self
            .paced
            .request(Method::Get, &url, None, None, &[], Retry::Safe)
        {
            Ok(answer) => Ok(answer),
            Err(WireError::NotSent(error)) => Err(error),
            Err(WireError::Uncertain) => Err(refuse(
                "host_unreachable",
                "The board did not answer. Nothing was changed locally.",
            )),
        }
    }

    fn document(&self, path: &str, what: &str) -> Result<Value> {
        let (status, raw) = self.get(path)?;
        if status != 200 {
            return Err(refuse(
                "discovery_failed",
                format!("The board answered {what} with HTTP status {status}. Nothing was sent."),
            ));
        }
        let document = decode(&raw).ok_or_else(|| {
            refuse(
                "discovery_invalid",
                format!("The board's {what} is not one JSON object. Nothing was sent."),
            )
        })?;
        if document["contract"] != CONTRACT {
            return Err(refuse(
                "unsupported_profile",
                format!("This origin does not describe an {CONTRACT} board. Nothing was sent."),
            ));
        }
        Ok(document)
    }

    fn discovered(&mut self) -> Result<Discovered> {
        if let Some(found) = &self.discovered {
            return Ok(found.clone());
        }
        let info = self.document("/v1/info", "its description (/v1/info)")?;
        let tls = self.paced.wire().tls_facts();
        if info["canonical_origin"].as_str() != Some(self.origin.as_str()) {
            return Err(refuse(
                "canonical_origin_mismatch",
                "The board says its canonical origin is another address than the one this \
                 client was given, so nothing more was read.",
            ));
        }
        let policy = self.document("/v1/policy", "its policy (/v1/policy)")?;
        let max_body = info["limits"]["max_body_bytes"]
            .as_i64()
            .and_then(|limit| usize::try_from(limit).ok())
            .filter(|limit| (1..=1_048_576).contains(limit))
            .unwrap_or(MAX_BODY_BYTES);
        let algorithms: Vec<String> = info["supported_algs"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .take(8)
            .map(|alg| shorten(&plain(alg, false), 64))
            .collect();
        let mut notices = Vec::new();
        for (name, value) in [
            ("board_reader_notice", &info["reader_notice"]),
            ("retention_notice", &policy["retention_notice"]),
            ("withdrawal", &policy["withdrawal"]),
            ("moderation", &policy["moderation"]),
            ("personal_data", &policy["personal_data"]),
            ("crawler_signal", &policy["crawler_signal"]),
        ] {
            if let Some(text) = words(value) {
                notices.push((name, text));
            }
        }
        let found = Discovered {
            max_body,
            info: BoardInfo {
                history: false,
                activities: vec![],
                file_limit: None,
                kind: crate::profiles::KIND_TOWN_SQUARE,
                title: "Town Square".to_owned(),
                profile: CONTRACT.to_owned(),
                visibility: "public".to_owned(),
                who_can_read: WHO_CAN_READ,
                retention_seconds: info["retention_seconds"].as_i64(),
                expiry_max_delay_seconds: None,
                max_payload_bytes: i64::try_from(max_body).ok(),
                capabilities: Capabilities {
                    anonymous_read: true,
                    writes_open: info["writes_enabled"] == true,
                    addressed_notes: false,
                    per_post_expiry: true,
                    author_delete: true,
                    removals_feed: true,
                    fresh_proof_per_retry: true,
                    conditional_post: false,
                    prefix_read: false,
                    persistent_rooms: false,
                    proof_of_work_bits: info["required_difficulty_bits"]
                        .as_u64()
                        .and_then(|bits| u8::try_from(bits).ok())
                        .filter(|bits| *bits <= 64),
                    accepted_algorithms: algorithms,
                },
                board_notices: notices,
                oversight: None,
                ending: None,
                charter: None,
                connection: Connection {
                    scheme: self.origin.split(':').next().unwrap_or_default().to_owned(),
                    tls,
                    // Reading the square needs no credential, and none exists here.
                    credential: crate::backend::Credential {
                        method: "none",
                        ..Default::default()
                    },
                },
            },
        };
        self.discovered = Some(found.clone());
        Ok(found)
    }

    /// One feed page, or the board's word that the pinned epoch is gone.
    fn feed(&self, path: &str) -> Result<Fetched> {
        let (status, raw) = self.get(path)?;
        if status == 409 && problem_code(status, &raw) == "epoch_changed" {
            return Ok(Fetched::EpochChanged);
        }
        if status != 200 {
            return Err(read_failed(status, &raw));
        }
        let page = decode(&raw)
            .filter(|page| page["contract"] == CONTRACT)
            .ok_or_else(invalid_page)?;
        Ok(Fetched::Page(page))
    }

    fn retired(error: BoardError) -> PageOutcome {
        PageOutcome::Retired { first_read: error }
    }
}

fn epoch_changed() -> BoardError {
    refuse(
        "epoch_changed",
        "The board's storage history changed (a new feed epoch), so earlier sequence numbers \
         cannot be compared. The whole board is read again.",
    )
}

impl Backend for TownSquare<'_> {
    fn discover(&mut self) -> Result<BoardInfo> {
        self.discovered().map(|found| found.info)
    }

    fn read_page(&mut self, at: &Cursor) -> Result<PageOutcome> {
        let found = self.discovered()?;
        let saved = match &at.after {
            None => None,
            Some(text) => match Position::decode(text) {
                Some(position) => Some(position),
                None => {
                    return Ok(Self::retired(refuse(
                        "invalid_cursor",
                        "The saved reading position is not one this client wrote, so the \
                         whole board is read again.",
                    )));
                }
            },
        };
        let after_seq = saved.as_ref().map_or(0, |position| position.after_seq);
        let mut path = format!("/v1/posts?after_seq={after_seq}&limit={PAGE_LIMIT}");
        if let Some(position) = &saved {
            path.push_str(&format!("&epoch={}", position.epoch));
        }
        let page = match self.feed(&path)? {
            Fetched::Page(page) => page,
            Fetched::EpochChanged if saved.is_some() => return Ok(Self::retired(epoch_changed())),
            Fetched::EpochChanged => return Err(invalid_page()),
        };
        let boundary = Boundary::from_page(&page).ok_or_else(invalid_page)?;
        if let Some(position) = &saved
            && let Some(reason) = resume(position, &boundary)
        {
            return Ok(Self::retired(reason));
        }
        let items = page["posts"].as_array().ok_or_else(invalid_page)?;
        let posts_more = page["has_more"].as_bool().ok_or_else(invalid_page)?;
        let next_after_seq = page["next_after_seq"].as_i64().ok_or_else(invalid_page)?;
        if next_after_seq < after_seq
            || (posts_more && next_after_seq == after_seq)
            || items.len() > PAGE_LIMIT
        {
            return Err(invalid_page());
        }
        let mut posts = Vec::new();
        let mut removed = Vec::new();
        for item in items {
            let post = post_from(item, found.max_body).ok_or_else(invalid_page)?;
            if post.sequence <= after_seq || post.sequence > next_after_seq {
                return Err(invalid_page());
            }
            let expired = post
                .expires_at
                .as_deref()
                .and_then(crate::time::parse_rfc3339)
                .is_none_or(|expires| expires <= self.now);
            if expired || post.state.as_deref() != Some("live") {
                removed.push(post.event_id);
            } else {
                posts.push(post);
            }
        }
        let epoch = boundary.epoch.clone();
        let change_cursor = saved
            .as_ref()
            .map_or(boundary.high_water_change_seq, |position| {
                position.after_change_seq
            });
        let at_posts = |change: i64| {
            Position {
                epoch: epoch.clone(),
                after_seq: next_after_seq,
                after_change_seq: change,
            }
            .encode()
        };
        // Finish the posts feed before following removals, so the change cursor of a fresh
        // read starts at the high-water mark of its first page.
        let later = Page {
            posts: posts.clone(),
            removed: removed.clone(),
            next: at_posts(change_cursor),
            has_more: true,
            prefix_sha256: None,
        };
        if posts_more {
            return Ok(PageOutcome::Page(later));
        }
        let path = format!(
            "/v1/changes?after_change_seq={change_cursor}&limit={PAGE_LIMIT}&epoch={epoch}"
        );
        // An epoch change or a gap between the two requests is found again, and handled,
        // by the posts read that the next page starts with.
        let changes = match self.feed(&path)? {
            Fetched::Page(changes) => changes,
            Fetched::EpochChanged => return Ok(PageOutcome::Page(later)),
        };
        let second = Boundary::from_page(&changes).ok_or_else(invalid_page)?;
        let held = Position {
            epoch: epoch.clone(),
            after_seq: next_after_seq,
            after_change_seq: change_cursor,
        };
        if resume(&held, &second).is_some() {
            return Ok(PageOutcome::Page(later));
        }
        let entries = changes["changes"].as_array().ok_or_else(invalid_page)?;
        let changes_more = changes["has_more"].as_bool().ok_or_else(invalid_page)?;
        let next_change = changes["next_after_change_seq"]
            .as_i64()
            .ok_or_else(invalid_page)?;
        if next_change < change_cursor
            || (changes_more && next_change == change_cursor)
            || entries.len() > PAGE_LIMIT
        {
            return Err(invalid_page());
        }
        for entry in entries {
            let sequence = entry["change_seq"].as_i64().ok_or_else(invalid_page)?;
            let post_id = entry["post_id"]
                .as_str()
                .filter(|id| valid_post_id(id))
                .ok_or_else(invalid_page)?;
            if sequence <= change_cursor || sequence > next_change {
                return Err(invalid_page());
            }
            // `published` is already covered by the posts feed. Any other kind this client
            // does not know is not a removal, so the post stays until its expiry.
            if matches!(
                entry["kind"].as_str(),
                Some("deleted_by_author" | "removed_by_operator")
            ) {
                removed.push(post_id.to_owned());
            }
        }
        Ok(PageOutcome::Page(Page {
            posts,
            removed,
            next: at_posts(next_change),
            has_more: changes_more,
            prefix_sha256: None,
        }))
    }

    /// Every post is on the square. A reply is filed under the post that started its
    /// thread (see [`thread_root`]); a post that replies to nothing starts its own thread.
    fn classify(&self, post: &Post, held: &BTreeMap<String, Post>) -> Listing {
        let root = thread_root(post, held);
        let root = root.as_str();
        Listing {
            kind: "square",
            key: format!("square:{root}"),
            label: format!("thread {}", root.chars().take(8).collect::<String>()),
        }
    }

    fn prepare(&mut self, _draft: &Draft) -> Result<Prepared> {
        Err(refuse("posting_unavailable", POSTING_CLOSED))
    }

    fn submit(&mut self, _prepared: &Prepared, _condition: Option<&Condition>) -> SubmitOutcome {
        SubmitOutcome::NotSent(refuse("posting_unavailable", POSTING_CLOSED))
    }

    fn matches(&self, _prepared: &Prepared, _post: &Post) -> bool {
        false
    }

    fn find_own(&mut self, _id: &str) -> Result<Lookup> {
        Err(refuse("posting_unavailable", POSTING_CLOSED))
    }

    fn delete_own(&mut self, _id: &str) -> Result<SubmitOutcome> {
        Err(refuse("posting_unavailable", POSTING_CLOSED))
    }

    fn pacing(&self) -> crate::pace::Report {
        self.paced.report()
    }
}

/// How many parents [`thread_root`] follows at most.
pub const MAX_THREAD_DEPTH: usize = 256;

/// The post that started the thread `post` is in: its parent's parent and so on, through
/// the posts this client holds. A parent this client does not hold (expired, removed or
/// never seen) is the root as far as anyone here can tell. The walk stops after
/// [`MAX_THREAD_DEPTH`] parents, and a chain that loops back on itself is filed under the
/// smallest id in the loop, so every post in it lands in the same thread.
pub fn thread_root(post: &Post, held: &BTreeMap<String, Post>) -> String {
    let mut visited = BTreeSet::new();
    let mut current = post;
    visited.insert(current.event_id.as_str());
    for _ in 0..MAX_THREAD_DEPTH {
        let Some(parent) = current.re.as_deref() else {
            return current.event_id.clone();
        };
        if visited.contains(parent) {
            // A loop: the board sent parents that point back into the chain.
            return visited
                .iter()
                .next()
                .map_or_else(|| parent.to_owned(), |id| (*id).to_owned());
        }
        match held.get(parent) {
            Some(found) => {
                visited.insert(parent);
                current = found;
            }
            None => return parent.to_owned(),
        }
    }
    current.event_id.clone()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn reply(id: &str, re: Option<&str>) -> Post {
        Post {
            event_id: id.to_owned(),
            re: re.map(str::to_owned),
            ..Post::default()
        }
    }

    #[test]
    fn replies_are_filed_under_the_post_that_started_the_thread() {
        let a = reply("a", None);
        let b = reply("b", Some("a"));
        let c = reply("c", Some("b"));
        let held: BTreeMap<String, Post> = [a.clone(), b.clone(), c.clone()]
            .into_iter()
            .map(|post| (post.event_id.clone(), post))
            .collect();
        let wire = crate::http::HttpWire::default();
        let square = TownSquare::new("https://square.example", &wire, 0);
        for post in [&a, &b, &c] {
            let listing = square.classify(post, &held);
            assert_eq!(listing.key, "square:a", "{}", post.event_id);
            assert_eq!(listing.label, "thread a");
        }
        // A parent this client does not hold is the root as far as it can tell.
        assert_eq!(thread_root(&reply("d", Some("gone")), &held), "gone");
        // A loop is filed under its smallest id, whichever post it is reached from.
        let looped: BTreeMap<String, Post> = [
            reply("x", Some("z")),
            reply("y", Some("x")),
            reply("z", Some("y")),
        ]
        .into_iter()
        .map(|post| (post.event_id.clone(), post))
        .collect();
        for post in looped.values() {
            assert_eq!(thread_root(post, &looped), "x");
        }
        assert_eq!(
            thread_root(&reply("self", Some("self")), &BTreeMap::new()),
            "self"
        );
        // A chain longer than the bound stops walking.
        let chain: BTreeMap<String, Post> = (0..=MAX_THREAD_DEPTH + 10)
            .map(|index| {
                let parent = index.checked_sub(1).map(|p| format!("p{p:04}"));
                let post = reply(&format!("p{index:04}"), parent.as_deref());
                (post.event_id.clone(), post)
            })
            .collect();
        let last = chain.values().last().unwrap();
        let root = thread_root(last, &chain);
        assert_ne!(root, "p0000");
        assert_eq!(root, format!("p{:04}", 10));
    }

    const EPOCH: &str = "0123456789abcdef0123456789abcdef";

    #[test]
    fn positions_round_trip_and_bad_ones_are_refused() {
        let position = Position {
            epoch: EPOCH.to_owned(),
            after_seq: 12,
            after_change_seq: 30,
        };
        assert_eq!(Position::decode(&position.encode()), Some(position));
        for bad in [
            "",
            "ts1",
            "ts2:0123456789abcdef0123456789abcdef:1:2",
            "ts1:0123456789ABCDEF0123456789ABCDEF:1:2",
            "ts1:0123456789abcdef0123456789abcdef:-1:2",
            "ts1:0123456789abcdef0123456789abcdef:1",
            "ts1:0123456789abcdef0123456789abcdef:1:2:3",
            "ts1:0123456789abcdef0123456789abcdef:1:",
            "ts1:0123456789abcdef0123456789abcdef:99999999999999999999:2",
        ] {
            assert_eq!(Position::decode(bad), None, "{bad}");
        }
    }

    #[test]
    fn the_resync_rules_apply_in_order() {
        let boundary = Boundary {
            epoch: EPOCH.to_owned(),
            oldest_retained_change_seq: 10,
            high_water_change_seq: 20,
        };
        let at = |epoch: &str, change: i64| Position {
            epoch: epoch.to_owned(),
            after_seq: 0,
            after_change_seq: change,
        };
        let code = |position: Position| resume(&position, &boundary).map(|error| error.code);
        assert_eq!(code(at(&"f".repeat(32), 15)), Some("epoch_changed"));
        assert_eq!(code(at(EPOCH, 21)), Some("cursor_ahead_of_high_water"));
        assert_eq!(code(at(EPOCH, 8)), Some("changes_gap"));
        assert_eq!(code(at(EPOCH, 9)), None);
        assert_eq!(code(at(EPOCH, 20)), None);
        assert!(
            Boundary::from_page(&json!({"epoch": EPOCH, "epoch_started_at": 1,
            "oldest_retained_change_seq": 1, "high_water_change_seq": 0}))
            .is_some()
        );
        assert!(
            Boundary::from_page(&json!({"epoch": "short", "epoch_started_at": 1,
            "oldest_retained_change_seq": 1, "high_water_change_seq": 0}))
            .is_none()
        );
        assert!(
            Boundary::from_page(&json!({"epoch": EPOCH,
            "oldest_retained_change_seq": 1, "high_water_change_seq": 0}))
            .is_none()
        );
    }

    #[test]
    fn a_post_needs_every_member_and_an_oversized_body_is_withheld() {
        let item = json!({"seq": 1, "post_id": "0b5c4b7e-61f4-4d3b-9c0a-2f1e3d4c5b6a",
            "parent_id": null, "key_id": "a".repeat(64), "alg": "ed25519+ml-dsa-65",
            "display_tag": "nova#aaaaaaaaaaaa", "body_text": "hi", "state": "live",
            "created_at": 1_797_638_400, "expires_at": 1_797_724_800});
        let post = post_from(&item, 8).unwrap();
        assert_eq!(post.text.as_deref(), Some("hi"));
        assert_eq!(post.expires_at.as_deref(), Some("2026-12-20T00:00:00Z"));
        let mut big = item.clone();
        big["body_text"] = json!("x".repeat(9));
        let withheld = post_from(&big, 8).unwrap();
        assert_eq!(
            (withheld.text, withheld.withheld.as_deref()),
            (None, Some("over_board_limit"))
        );
        for (member, value) in [
            ("seq", json!(0)),
            ("post_id", json!("NOT-HEX")),
            ("parent_id", json!(7)),
            ("key_id", json!("short")),
            ("display_tag", json!("")),
            ("alg", json!("x".repeat(129))),
            ("state", json!(null)),
            ("created_at", json!(-1)),
            ("expires_at", json!("tomorrow")),
            ("body_text", json!(1)),
        ] {
            let mut broken = item.clone();
            broken[member] = value;
            assert!(post_from(&broken, 8).is_none(), "{member}");
        }
    }
}
