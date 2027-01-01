//! The backend-neutral core: the local view, unread state and listings. Everything
//! protocol-specific goes through a [`Backend`].

use crate::backend::{
    Backend, BoardInfo, CharterPointerInfo, Cursor, EndingPlanInfo, HostedRoomDescriptor, Listing,
    OversightNoticeInfo, PageOutcome, RoomOp, RoomOpResult,
};
use crate::client::ClientFile;
use crate::keys::{HANDLE_STATUS, short_fingerprint, split_tag, standing, valid_handle};
use crate::state::{Post, State, identity_tag, path_for};
use crate::text::{links, plain, sanitize, shorten};
use crate::time::{countdown, parse_rfc3339, rfc3339};
use crate::{
    BOARD_FORMAT, CONTENT_TRUST, DRAFTS_LOCAL_NOTICE, ENDING_NO_GUARANTEE_NOTICE, EXPORT_NOTICE,
    LEAVE_NOTICE, MAX_LOCAL_POSTS, MAX_READ_REQUESTS, OPERATOR_NOTICE, READER_NOTICE,
    READING_NOTICE, RETENTION_NOTICE, ROOMS_NOTICE, Result, WITHHELD, refuse,
};
use crate::{BoardError, DIGEST_NOTICE};
use agentciv_archive::issue::files::{ensure_absent, read_key_file, write_new};
use agentciv_archive::issue::{IssueOptions, MlDsaRandomness, SealKey, issue_seal};
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

/// Where a digest starts.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub enum DigestStart {
    /// At the first unread post.
    #[default]
    FirstUnread,
    /// After the post a digest cursor names.
    After(String),
    /// After where the last digest stopped, kept in the state file; at the first unread
    /// post when the last digest finished.
    Resume,
}

/// What one digest may hold.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DigestRequest {
    pub max_posts: usize,
    pub max_bytes: usize,
    pub start: DigestStart,
    pub peek: bool,
}

impl Default for DigestRequest {
    fn default() -> Self {
        Self {
            max_posts: DIGEST_POSTS,
            max_bytes: DIGEST_BYTES,
            start: DigestStart::FirstUnread,
            peek: false,
        }
    }
}

/// Digest budget defaults and bounds.
pub const DIGEST_POSTS: usize = 50;
pub const DIGEST_MAX_POSTS: usize = 1000;
pub const DIGEST_BYTES: usize = 32 * 1024;
pub const DIGEST_MIN_BYTES: usize = 1024;
pub const DIGEST_MAX_BYTES: usize = 8 * 1024 * 1024;
const DIGEST_CURSOR: &str = "d1";
const MAX_DIGEST_CURSOR: usize = 4096;

struct DigestPosition {
    generation: u64,
    sequence: i64,
    event_id: String,
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn unhex(text: &str) -> Option<Vec<u8>> {
    if !text.len().is_multiple_of(2)
        || !text
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    {
        return None;
    }
    (0..text.len())
        .step_by(2)
        .map(|at| u8::from_str_radix(&text[at..at + 2], 16).ok())
        .collect()
}

fn json_length(value: &Value) -> usize {
    serde_json::to_string(value).map_or(0, |text| text.len())
}

/// Cut an entry's text so the whole entry fits `budget` bytes of JSON, and say so.
fn fit(mut entry: Value, budget: usize) -> Value {
    let Some(text) = entry["text"].as_str().map(str::to_owned) else {
        return entry;
    };
    entry["text"] = json!("");
    entry["text_truncated"] = json!(true);
    entry["text_full_bytes"] = json!(text.len());
    let mut room = budget.saturating_sub(json_length(&entry));
    let mut kept = String::new();
    for character in text.chars() {
        let cost = json_length(&json!(character.to_string())) - 2;
        if cost > room {
            break;
        }
        room -= cost;
        kept.push(character);
    }
    // The links listed are the ones in the text shown, so a link cut off is not listed
    // as if it were there. The cleaning counts still describe the whole text.
    let mut found = links_json(&kept);
    // A link with no separator between it and the cut may itself be cut (trailing
    // punctuation included), so it is not listed with a wrong host.
    let separator = |c: char| c.is_whitespace() || matches!(c, '<' | '>' | '"' | '`');
    if found
        .last()
        .and_then(|link| link["shown"].as_str())
        .and_then(|shown| kept.rfind(shown).map(|at| &kept[at + shown.len()..]))
        .is_some_and(|rest| !rest.contains(separator))
    {
        found.pop();
    }
    if let Some(object) = entry.as_object_mut() {
        if found.is_empty() {
            object.remove("links");
        } else if object.contains_key("links") {
            object.insert("links".to_owned(), Value::Array(found));
        }
    }
    entry["text"] = json!(kept);
    entry
}

/// The links in already sanitized text, as an entry lists them. Never opened.
fn links_json(text: &str) -> Vec<Value> {
    links(text)
        .iter()
        .map(|link| {
            json!({
                "shown": link.shown,
                "host_ascii": link.host_ascii,
                "international": link.international,
                "opened": false,
            })
        })
        .collect()
}

pub struct Session<'a> {
    pub client: ClientFile,
    /// The profile name the visitor chose with `--board`. When present, output names the
    /// board by it instead of by its world id.
    pub board_name: Option<String>,
    pub state: State,
    pub state_directory: PathBuf,
    pub backend: Box<dyn Backend + 'a>,
    /// The time, in Unix seconds, that decides which posts have expired.
    pub now: i64,
    /// Handles the visitor asked to watch on every board (`keys watch`), read once on open.
    pub watched: Vec<String>,
}

/// The longest handle shown before it is cut; the board's own limit is 24 characters.
pub const MAX_SHOWN_HANDLE: usize = 40;

/// Name and identity fields shared by every result, the board named by its profile name
/// when there is one.
pub fn identity(client: &ClientFile, board_name: Option<&str>) -> Value {
    let mut value = json!({"principal": plain(&client.principal, false)});
    match board_name {
        Some(name) => value["board_name"] = json!(plain(name, false)),
        None => value["world"] = json!(plain(&client.world, false)),
    }
    value
}

/// The connection facts this client observed, in JSON. A fact it could not observe is
/// reported as not observed, never guessed.
pub fn connection(info: &BoardInfo) -> Value {
    let tls = info.connection.tls.as_ref();
    let state = match (info.connection.scheme.as_str(), tls) {
        ("http", _) => "plain_http_loopback",
        (_, Some(facts)) if facts.post_quantum => "post_quantum_hybrid",
        (_, Some(_)) => "classical",
        _ => "not_observed",
    };
    json!({
        "scheme": info.connection.scheme,
        "tls_protocol": tls.map(|facts| facts.protocol.clone()),
        "key_exchange_group": tls.map(|facts| facts.group.clone()),
        "key_exchange": state,
        "authentication": authentication(&info.connection.credential),
    })
}

/// How this client authenticates, as facts: the method, and for a key its algorithm, key
/// id, fingerprint and stated expiry. Never the token or the private key.
pub fn authentication(credential: &crate::backend::Credential) -> Value {
    let method = match credential.method {
        "" => "none",
        method => method,
    };
    let mut value = json!({"method": method});
    if method == "signed_request" {
        let key_id = credential.key_id.clone().unwrap_or_default();
        value["alg"] = json!(credential.alg);
        value["key_id"] = json!(credential.key_id);
        value["fingerprint"] = json!(crate::signing::fingerprint(&key_id));
        value["offered_by_board"] = json!(credential.offered);
        value["key_not_after"] = json!(credential.not_after.and_then(crate::time::rfc3339));
        value["key_expiry"] = json!(credential.expiry.unwrap_or("not_stated"));
        value["key_file_permissions"] = json!(crate::signing::permission_word());
        value["bearer_token_sent"] = json!(false);
    }
    value
}

impl<'a> Session<'a> {
    pub fn open(
        client: ClientFile,
        board_name: Option<String>,
        state_directory: &Path,
        backend: Box<dyn Backend + 'a>,
    ) -> Result<Self> {
        Self::open_at(
            client,
            board_name,
            state_directory,
            backend,
            crate::time::now(),
        )
    }

    /// Open with an explicit clock. Posts that expired by `now` are purged from the state
    /// file before anything else happens.
    pub fn open_at(
        client: ClientFile,
        board_name: Option<String>,
        state_directory: &Path,
        backend: Box<dyn Backend + 'a>,
        now: i64,
    ) -> Result<Self> {
        let mut state = State::load(state_directory, &client)?;
        if state.purge_expired(now) > 0 {
            state.save()?;
        }
        Ok(Self {
            client,
            board_name,
            state,
            state_directory: state_directory.to_owned(),
            backend,
            now,
            watched: crate::trust::watched(state_directory).unwrap_or_default(),
        })
    }

    /// Open a pure in-memory session that never reads from or writes to disk.
    pub fn open_in_memory(
        client: ClientFile,
        board_name: Option<String>,
        backend: Box<dyn Backend + 'a>,
        now: i64,
    ) -> Self {
        Self {
            state: State::in_memory(&client),
            client,
            board_name,
            state_directory: PathBuf::new(),
            backend,
            now,
            watched: Vec::new(),
        }
    }

    pub fn scrub(&self, text: &str) -> String {
        if self.client.token.is_empty() {
            return text.to_owned();
        }
        text.replace(&self.client.token, WITHHELD)
    }

    /// The board's own description. The backend sends no credential for it.
    pub fn info(&mut self) -> Result<BoardInfo> {
        self.backend.discover()
    }

    pub fn conversation(&self, post: &Post) -> Listing {
        self.backend.classify(post, &self.state.posts)
    }

    /// Fetch what the host shows after the saved cursor and fold it into the local view.
    ///
    /// The cursor moves only in the same atomic write that stores the page it ends. An
    /// event is identified by its exact id, so a replayed page adds nothing. When the host
    /// retires the cursor, the whole view is read again from the start: ids already seen
    /// stay seen, and local copies the host no longer shows are dropped once that
    /// traversal completes.
    pub fn sync(&mut self) -> Result<Value> {
        let info = self.info()?;
        // A pending rebuild must not retry the same unsupported prefix after a restart.
        let mut prefix_ok = info.capabilities.prefix_read
            && !(self.state.resync_pending
                && self.state.resync_reason.as_deref() == Some("prefix_unavailable"));
        if self.state.resync_pending {
            self.state.cursor = None;
        }
        if self.state.cursor.is_none() {
            self.state.cursor_mode = if prefix_ok { "prefix" } else { "base" }.to_owned();
        }
        let mut from_start = self.state.cursor.is_none();
        let mut resynced = self.state.resync_pending;
        let commons = info.kind == crate::profiles::KIND_HTTP_COMMONS;
        let mut reason = self.state.resync_reason.clone();
        let mut expired_through = None;
        let mut visited = BTreeSet::new();
        let mut arrived = 0;
        let expiring = info.capabilities.per_post_expiry;
        let seen_at = rfc3339(self.now).unwrap_or_default();
        for _ in 0..MAX_READ_REQUESTS {
            let prefix_mode = prefix_ok && self.state.cursor_mode == "prefix";
            let at = Cursor {
                after: self.state.cursor.clone(),
                validate: prefix_mode,
            };
            let (outcome, horizon) = self.backend.read_page_with_expiry(&at)?;
            let page = match outcome {
                PageOutcome::Page(page) => page,
                PageOutcome::Retired { first_read } => {
                    if self.state.cursor.is_none() {
                        if !prefix_mode {
                            return Err(first_read);
                        }
                        // The view is outside the host's optional validation bounds: read it plainly.
                        prefix_ok = false;
                        self.state.cursor_mode = "base".to_owned();
                        continue;
                    }
                    if prefix_mode && first_read.code == "prefix_unavailable" {
                        prefix_ok = false;
                    }
                    reason = Some(first_read.code.to_owned());
                    expired_through = horizon;
                    if commons {
                        self.state.resync_reason.clone_from(&reason);
                    }
                    // Positions from before a re-read are never trusted to skip a post.
                    self.state.visit.generation += 1;
                    self.state.visit.digest_cursor = None;
                    self.state.cursor = None;
                    self.state.prefix_sha256 = None;
                    self.state.resync_pending = true;
                    self.state.cursor_mode = if prefix_ok { "prefix" } else { "base" }.to_owned();
                    from_start = true;
                    resynced = true;
                    visited.clear();
                    self.state.save()?;
                    continue;
                }
            };
            for post in page.posts {
                let expired = post
                    .expires_at
                    .as_deref()
                    .and_then(parse_rfc3339)
                    .is_some_and(|expires| expires <= self.now);
                if expired {
                    self.state.posts.remove(&post.event_id);
                    continue;
                }
                visited.insert(post.event_id.clone());
                if let (Some(key_id), Some(tag)) = (&post.author_key_id, &post.handle) {
                    let (handle, _) = split_tag(tag);
                    crate::keys::observe(
                        &mut self.state.keys,
                        key_id,
                        handle,
                        post.author_alg.as_deref(),
                        &seen_at,
                    );
                }
                if self.state.seen.insert(post.event_id.clone())
                    && post.is_message()
                    && post.author != self.client.principal
                {
                    arrived += 1;
                }
                if commons
                    && resynced
                    && self
                        .state
                        .posts
                        .get(&post.event_id)
                        .is_some_and(|old| old != &post)
                {
                    self.state.resync_changed.insert(post.event_id.clone());
                }
                self.state.posts.insert(post.event_id.clone(), post);
            }
            // A removal drops the local copy. The id stays seen, so it never counts as new.
            for gone in &page.removed {
                self.state.posts.remove(gone);
                visited.remove(gone);
            }
            if self.state.posts.len() > MAX_LOCAL_POSTS {
                return Err(refuse(
                    "board_too_large",
                    "This room holds more posts than this client keeps. The reading position was kept.",
                ));
            }
            let done = !page.has_more;
            let mut dropped = Vec::new();
            if done && from_start {
                if commons && resynced {
                    dropped = self
                        .state
                        .posts
                        .keys()
                        .filter(|id| !visited.contains(*id))
                        .map(|id| plain(id, false))
                        .collect();
                }
                self.state
                    .posts
                    .retain(|event_id, _| visited.contains(event_id));
                self.state.resync_pending = false;
            }
            if done && expiring {
                // On a board where every post expires, an id the board no longer shows
                // never comes back, so its seen and read marks are dropped with it.
                self.state.purge_expired(self.now);
                let live = &self.state.posts;
                self.state.seen.retain(|id| live.contains_key(id));
                self.state.read.retain(|id| live.contains_key(id));
            }
            self.state.cursor = Some(page.next);
            self.state.prefix_sha256 = page.prefix_sha256.filter(|_| prefix_mode);
            let mut changed = Vec::new();
            if done {
                self.state.visit.last_visit_at = Some(seen_at.clone());
                self.state.resync_reason = None;
                changed = std::mem::take(&mut self.state.resync_changed)
                    .into_iter()
                    .filter(|id| visited.contains(id))
                    .map(|id| plain(&id, false))
                    .collect();
            }
            self.state.save()?;
            if done {
                let mut result = json!({"arrived": arrived, "resynced": resynced,
                    "connection": connection(&info)});
                if let Some(reason) = reason {
                    result["resync_reason"] = json!(reason);
                }
                if commons && resynced {
                    result["history_gap_possible"] = json!(true);
                    if let Some(sequence) = expired_through {
                        result["history_expired"] = json!(true);
                        result["expired_through_sequence"] = json!(sequence);
                    }
                    result["changed_count"] = json!(changed.len());
                    result["dropped_count"] = json!(dropped.len());
                    changed.truncate(20);
                    dropped.truncate(20);
                    result["changed_event_ids"] = json!(changed);
                    result["dropped_event_ids"] = json!(dropped);
                }
                return Ok(result);
            }
        }
        Err(refuse(
            "board_too_large",
            "This room needs more read requests than this client makes in one run. Run the \
             command again to continue.",
        ))
    }

    pub fn ordered(&self) -> Vec<Post> {
        let mut posts: Vec<Post> = self.state.posts.values().cloned().collect();
        posts.sort_by(|left, right| {
            (left.sequence, &left.event_id).cmp(&(right.sequence, &right.event_id))
        });
        posts
    }

    pub fn unread(&self, post: &Post) -> bool {
        post.is_message()
            && post.author != self.client.principal
            && !self.state.read.contains(&post.event_id)
    }

    pub fn parent(&self, event_id: &str) -> Value {
        let found = self.state.posts.get(event_id);
        json!({
            "event_id": plain(event_id, false),
            "visible": found.is_some(),
            "author": found.map(|post| plain(&post.author, false)),
            "note": match found {
                None => "parent not visible to you",
                Some(post) if post.text.is_none() => "parent content unavailable",
                Some(_) => "parent is in your view",
            },
        })
    }

    /// The facts about one post, already made safe to print.
    pub fn entry(&self, post: &Post) -> Value {
        self.entry_in(post, &self.state.posts)
    }

    /// Same as [`Self::entry`], comparing repeated text across `posts` (e.g. a history page).
    pub fn entry_in(&self, post: &Post, posts: &std::collections::BTreeMap<String, Post>) -> Value {
        let Listing { kind, label, .. } = self.conversation(post);
        let mut raw_fields = vec![&post.event_id, &post.author, &post.timestamp];
        raw_fields.extend(post.to.iter());
        raw_fields.extend(post.topic.iter().chain(&post.re).chain(&post.message_id));
        let escaped = raw_fields.iter().any(|item| plain(item, false) != **item)
            || post
                .text
                .as_ref()
                .is_some_and(|text| plain(text, true) != *text);
        let line = |item: &String| plain(item, false);
        let mut entry = json!({
            "event_id": line(&post.event_id),
            "sequence": post.sequence,
            "timestamp": line(&post.timestamp),
            "kind": line(&post.kind),
            "author": line(&post.author),
            "to": post.to.iter().map(line).collect::<Vec<_>>(),
            "audience": post.audience().iter().map(line).collect::<Vec<_>>(),
            "message_id": post.message_id.as_ref().map(line),
            "room": post.topic.as_ref().map(line),
            "room_id": post.room_id.as_ref().map(line),
            "listed_under": {"kind": kind, "label": plain(&label, false)},
            "parent": post.re.as_ref().map(|parent| self.parent(parent)),
            "text": post.text.as_ref().map(|text| plain(text, true)),
            "own": post.author == self.client.principal,
            "unread": self.unread(post),
            "control_characters_escaped": escaped,
            "content_trust": CONTENT_TRUST,
        });
        if let Some(text) = &post.text {
            if self.backend.advertises_files()
                && agentciv_attachments::key(&post.event_id).is_some()
                && let Some(offer) = agentciv_attachments::Offer::parse(text)
                && self.scrub(&offer.text()) == offer.text()
            {
                entry["file_offer"] = json!(offer);
            }
            let cleaned = sanitize(text);
            if cleaned.changed() {
                entry["text_cleaning"] = json!({
                    "escape_sequences_removed": cleaned.sequences_removed,
                    "control_characters_removed": cleaned.controls_removed,
                    "bidi_controls_shown": cleaned.bidi_shown,
                    "zero_width_characters_shown": cleaned.zero_width_shown,
                    "other_hidden_characters_shown": cleaned.other_shown,
                });
            }
            let found = links_json(&cleaned.text);
            if !found.is_empty() {
                entry["links"] = Value::Array(found);
            }
        }
        if let Some(reason) = &post.withheld {
            entry["text_withheld"] = json!(line(reason));
        }
        if let Some(expires) = &post.expires_at {
            entry["expires_at"] = json!(line(expires));
            let left = parse_rfc3339(expires).map(|at| (at - self.now).max(0));
            entry["expires_in_seconds"] = json!(left);
            entry["expires_in"] = json!(left.map(countdown));
        }
        if let Some(state) = &post.state {
            entry["state"] = json!(line(state));
        }
        if let Some(key_id) = &post.author_key_id {
            entry["author_key"] = self.author_key(key_id, post.handle.as_deref());
        }
        let notices = self.trust_notices_in(post, posts);
        if !notices.is_empty() {
            entry["trust_notices"] = Value::Array(notices);
        }
        entry
    }

    /// Neutral facts about keys and bytes for one post (#523): a handle seen under another
    /// key, and the same text posted by several authors close in time. Never a verdict.
    pub fn trust_notices(&self, post: &Post) -> Vec<Value> {
        self.trust_notices_in(post, &self.state.posts)
    }

    pub fn trust_notices_in(
        &self,
        post: &Post,
        posts: &std::collections::BTreeMap<String, Post>,
    ) -> Vec<Value> {
        let mut notices = Vec::new();
        if let (Some(key_id), Some(tag)) = (&post.author_key_id, &post.handle) {
            let (handle, _) = split_tag(tag);
            let own = self
                .client
                .signing_key
                .as_ref()
                .map(|key| key.key_id().to_owned());
            notices.extend(crate::trust::handle_key(
                &self.state.keys,
                key_id,
                handle,
                own.as_deref(),
                &self.watched,
            ));
        }
        notices.extend(crate::trust::repeated_text(posts, post));
        notices
    }

    /// Who wrote a post on a board with signed authorship: the key first, then the
    /// self-declared handle, with everything the local key record says about both.
    pub fn author_key(&self, key_id: &str, tag: Option<&str>) -> Value {
        let tag = tag.unwrap_or_default();
        let (handle, suffix) = split_tag(tag);
        let fingerprint = short_fingerprint(key_id);
        let found = standing(&self.state.keys, key_id, handle);
        let seen = self.state.keys.get(key_id);
        json!({
            "key_id": plain(key_id, false),
            "fingerprint": fingerprint.as_ref().map(|fp| format!("fp:{fp}")),
            "handle": shorten(&plain(handle, false), MAX_SHOWN_HANDLE),
            "handle_status": HANDLE_STATUS,
            "handle_within_contract": valid_handle(handle),
            "display_tag_matches_key": suffix.is_some() && suffix == fingerprint.as_deref(),
            "algorithm": seen.and_then(|seen| seen.alg.as_deref()).map(|alg| plain(alg, false)),
            "first_seen": seen.map(|seen| seen.first_seen.clone()),
            "same_handle_other_keys": found
                .same_handle_other_keys
                .iter()
                .map(|fp| format!("fp:{fp}"))
                .collect::<Vec<_>>(),
            "changed_key": found.changed_key,
            "looks_like": found
                .looks_like
                .iter()
                .map(|(other, fp)| json!({
                    "handle": shorten(&plain(other, false), MAX_SHOWN_HANDLE),
                    "fingerprint": format!("fp:{fp}"),
                }))
                .collect::<Vec<_>>(),
            "other_handles_for_this_key": found
                .other_handles_for_key
                .iter()
                .map(|other| shorten(&plain(other, false), MAX_SHOWN_HANDLE))
                .collect::<Vec<_>>(),
        })
    }

    /// Every author key in the local record, oldest first. Nothing is sent.
    pub fn keys(&self) -> Value {
        let mut seen: Vec<(&String, &crate::state::KeySeen)> = self.state.keys.iter().collect();
        seen.sort_by_key(|(_, key)| key.order);
        let keys: Vec<Value> = seen
            .into_iter()
            .map(|(key_id, key)| {
                let mut value = self.author_key(key_id, Some(&key.handle));
                value["last_seen"] = json!(key.last_seen);
                value
            })
            .collect();
        let mut result = self.base("keys");
        result["sent"] = json!(false);
        result["keys"] = Value::Array(keys);
        if let Some(key) = &self.client.signing_key {
            result["signing_key"] = json!({
                "alg": key.alg().as_str(),
                "key_id": key.key_id(),
                "fingerprint": crate::signing::fingerprint(key.key_id()),
                "key_not_after": self.client.key_not_after.and_then(crate::time::rfc3339),
            });
        }
        result["keys_notice"] = json!(
            "A handle is chosen by its author and proves nothing. The key fingerprint is \
             what stays the same. Compare a fingerprint with someone through another channel \
             before trusting a handle."
        );
        result["watched_handles"] = json!(
            self.watched
                .iter()
                .map(|handle| plain(handle, false))
                .collect::<Vec<_>>()
        );
        result
    }

    pub fn base(&self, command: &str) -> Value {
        let mut result = identity(&self.client, self.board_name.as_deref());
        result["board"] = json!(BOARD_FORMAT);
        result["command"] = json!(command);
        if command == "welcome" {
            result["client_version"] = json!(env!("CARGO_PKG_VERSION"));
            result["client_revision"] = json!(crate::client_revision());
        }
        result["reader_notice"] = json!(READER_NOTICE);
        result["content_trust"] = json!(CONTENT_TRUST);
        if self.client.world == crate::town_square::SQUARE_WORLD && self.client.token.is_empty() {
            result["board_kind"] = json!(crate::profiles::KIND_TOWN_SQUARE);
        }
        result
    }

    fn mark(&mut self, posts: &[Post], peek: bool) -> Result<bool> {
        if peek {
            return Ok(false);
        }
        let mut changed = false;
        for post in posts {
            if self.unread(post) {
                changed |= self.state.read.insert(post.event_id.clone());
            }
        }
        if changed {
            self.state.visit.last_read_at = rfc3339(self.now);
            self.state.save()?;
        }
        Ok(true)
    }

    fn listing(
        &mut self,
        command: &str,
        posts: Vec<Post>,
        peek: bool,
        sync: Value,
    ) -> Result<Value> {
        let entries: Vec<Value> = posts.iter().map(|post| self.entry(post)).collect();
        let marked = self.mark(&posts, peek)?;
        let mut result = self.base(command);
        result["sync"] = sync;
        result["posts"] = Value::Array(entries);
        result["marked_read"] = json!(marked);
        Ok(result)
    }

    pub fn search_result(
        &mut self,
        text: &str,
        room: Option<&str>,
        after: Option<&str>,
    ) -> Result<Value> {
        self.info()?;
        let (posts, next) = self.backend.search(text, room, after)?;
        let mut combined = self.state.posts.clone();
        for post in &posts {
            combined.insert(post.event_id.clone(), post.clone());
        }
        let mut result = self.base("search");
        result["posts"] = Value::Array(posts.iter().map(|p| self.entry_in(p, &combined)).collect());
        result["notice"] = json!(if next.is_some() {
            "Partial results. More history remains, even if this page has no matches."
        } else {
            "End of search. Nothing marked read."
        });
        result["next"] = json!(next);
        Ok(result)
    }

    pub fn welcome(&mut self) -> Result<Value> {
        let info = self.info()?;
        if info.kind == crate::profiles::KIND_TOWN_SQUARE {
            return Ok(self.welcome_square(&info));
        }
        let mut result = self.base("welcome");
        if self.backend.offers_search() {
            result["server_search"] = json!(true);
        }
        if let Some(limit) = info.file_limit {
            result["attachments"] = json!({"max_file_bytes": limit});
        }
        if !info.activities.is_empty() {
            result["activities"] = json!(info.activities);
            result["activity_binding"] = json!(crate::state::identity_tag(&self.client));
        }
        let roster: Vec<String> = if self.client.roster_known() {
            self.client
                .members
                .iter()
                .map(|member| plain(member, false))
                .collect()
        } else {
            Vec::new()
        };
        for (key, value) in [
            ("title", json!(plain(&info.title, false))),
            ("profile", json!(info.profile)),
            ("visibility", json!(plain(&info.visibility, false))),
            ("visibility_rule", json!(info.who_can_read)),
            ("terms_revision", json!(self.backend.terms_revision())),
            ("retention_seconds", json!(info.retention_seconds)),
            (
                "expiry_max_delay_seconds",
                json!(info.expiry_max_delay_seconds),
            ),
            (
                "retention_notice",
                json!(match info.expiry_max_delay_seconds {
                    Some(delay) => format!(
                        "The host advertises expiry after this interval and removal within another {delay} seconds while running and writable. Copies may remain."
                    ),
                    None => RETENTION_NOTICE.to_owned(),
                }),
            ),
            ("payload_limit_bytes", json!(info.max_payload_bytes)),
            ("operator_notice", json!(OPERATOR_NOTICE)),
            ("reading_notice", json!(READING_NOTICE)),
            ("rooms_notice", json!(ROOMS_NOTICE)),
            ("drafts_notice", json!(DRAFTS_LOCAL_NOTICE)),
            (
                "conditional_post_available",
                json!(info.capabilities.conditional_post),
            ),
            ("rooms_v1", json!(info.capabilities.persistent_rooms)),
            ("roster", json!(roster)),
            (
                "state_file",
                if self.state.in_memory {
                    serde_json::Value::Null
                } else {
                    json!(
                        path_for(&self.state_directory, &self.client)
                            .display()
                            .to_string()
                    )
                },
            ),
            ("credential_sent", json!(false)),
            ("connection", connection(&info)),
        ] {
            result[key] = value;
        }
        if let Some(oversight) = &info.oversight {
            result["oversight"] = plain_oversight_json(oversight);
        }
        if let Some(ending) = &info.ending {
            result["ending"] = plain_ending_json(ending);
            result["ending_notice"] = json!(ENDING_NO_GUARANTEE_NOTICE);
        }
        if let Some(charter) = &info.charter {
            result["charter"] = plain_charter_json(charter);
        }
        Ok(result)
    }

    /// Operator oversight notice, ending plan, charter pointer, cached notice events and
    /// local draft guarantees for a private HTTP Commons board.
    pub fn powers(&mut self) -> Result<Value> {
        let info = self.info()?;
        let notices = self.notice_events();
        let retention_notice = match info.expiry_max_delay_seconds {
            Some(delay) => format!(
                "The host advertises expiry after this interval and removal within another {delay} seconds while running and writable. Copies may remain."
            ),
            None => RETENTION_NOTICE.to_owned(),
        };
        let cache_source = if self.state.cursor.is_none() && self.state.posts.is_empty() {
            "local_cache_empty_run_new_peek_to_sync"
        } else {
            "local_cache"
        };
        let mut result = self.base("powers");
        for (key, value) in [
            ("title", json!(plain(&info.title, false))),
            ("profile", json!(info.profile)),
            ("visibility", json!(plain(&info.visibility, false))),
            ("visibility_rule", json!(info.who_can_read)),
            ("terms_revision", json!(self.backend.terms_revision())),
            ("retention_seconds", json!(info.retention_seconds)),
            (
                "expiry_max_delay_seconds",
                json!(info.expiry_max_delay_seconds),
            ),
            ("retention_notice", json!(retention_notice)),
            ("operator_notice", json!(OPERATOR_NOTICE)),
            ("reading_notice", json!(READING_NOTICE)),
            ("drafts_notice", json!(DRAFTS_LOCAL_NOTICE)),
            ("ending_notice", json!(ENDING_NO_GUARANTEE_NOTICE)),
            ("export_notice", json!(EXPORT_NOTICE)),
            (
                "oversight",
                info.oversight
                    .as_ref()
                    .map_or(Value::Null, plain_oversight_json),
            ),
            (
                "ending",
                info.ending.as_ref().map_or(Value::Null, plain_ending_json),
            ),
            (
                "charter",
                info.charter
                    .as_ref()
                    .map_or(Value::Null, plain_charter_json),
            ),
            ("notice_events", Value::Array(notices)),
            ("notice_events_source", json!(cache_source)),
            ("credential_sent", json!(false)),
            ("connection", connection(&info)),
            (
                "message",
                json!(
                    "Operator notices, ending plan and local draft rules checked from discovery and local cache."
                ),
            ),
        ] {
            result[key] = value;
        }
        Ok(result)
    }

    /// Export posts authored by your principal to a new file (`plain` offline or `bundle`
    /// fetched from raw events with optional detached archive seal).
    pub fn export_own_posts(
        &mut self,
        out: &Path,
        format: &str,
        seal_key: Option<&Path>,
        omit_marked: bool,
        confirm: Option<&str>,
    ) -> Result<Value> {
        if !matches!(format, "plain" | "bundle") {
            return Err(refuse(
                "usage",
                "--format takes plain or bundle. Nothing was written.",
            ));
        }
        if format == "plain" && seal_key.is_some() {
            return Err(refuse(
                "usage",
                "--seal-key requires --format bundle. Nothing was written.",
            ));
        }
        let map_write_err = |code: &'static str| {
            refuse(
                code,
                match code {
                    "output_exists" => "A file already exists there, so nothing was written.",
                    _ => "The export file could not be written. Nothing was written.",
                },
            )
        };
        ensure_absent(out).map_err(map_write_err)?;
        // Posts marked not for outside on this device leave only on a deliberate choice,
        // checked before any request. Fail closed if the local notes file is unusable.
        let marked_all = if self.state.in_memory {
            BTreeSet::new()
        } else {
            crate::notes::marked_events(&self.state_directory, &self.client)?
        };
        let marked_own: BTreeSet<String> = marked_all
            .iter()
            .filter(|id| {
                self.state
                    .posts
                    .get(*id)
                    .is_some_and(|post| post.author == self.client.principal)
            })
            .cloned()
            .collect();
        if !marked_own.is_empty() && !omit_marked {
            let code = crate::notes::export_code(out, &marked_own);
            if confirm != Some(code.as_str()) {
                return self.export_marked_refusal(out, format, seal_key, &marked_own, &code);
            }
        }
        let leave_out = |id: &str| omit_marked && marked_all.contains(id);

        if format == "plain" {
            let all_own: Vec<Post> = self
                .ordered()
                .into_iter()
                .filter(|post| {
                    post.is_message()
                        && post.author == self.client.principal
                        && post.withheld.is_none()
                })
                .collect();
            let left_out = all_own.iter().filter(|p| leave_out(&p.event_id)).count();
            let own_posts: Vec<Post> = all_own
                .into_iter()
                .filter(|p| !leave_out(&p.event_id))
                .collect();
            let board_label = self
                .board_name
                .as_deref()
                .map(|name| plain(name, false))
                .unwrap_or_else(|| plain(&self.client.world, false));
            let mut text = format!(
                "AgentCiv board export (plain text; own recorded posts from local view)\n\
                 Board: {board_label}\n\
                 World: {}\n\
                 Principal: {}\n\
                 Posts exported: {}\n\
                 Source: local client view only (0 requests sent). Run new --peek or history if posts may be missing.\n\
                 Note: {EXPORT_NOTICE}\n",
                plain(&self.client.world, false),
                plain(&self.client.principal, false),
                own_posts.len(),
            );
            if own_posts.is_empty() {
                text.push_str(
                    "\nNo recorded posts by your principal are in the current local view.\n",
                );
            } else {
                for post in &own_posts {
                    let recipients: Vec<String> =
                        post.to.iter().map(|item| plain(item, false)).collect();
                    let topic = post
                        .topic
                        .as_deref()
                        .map(|t| format!("  room: {}", plain(t, false)))
                        .unwrap_or_default();
                    let parent = post
                        .re
                        .as_deref()
                        .map(|id| format!("  re: {}", plain(id, false)))
                        .unwrap_or_default();
                    text.push_str(&format!(
                        "\n[{}] {}  {}  to: {}{}{}\n",
                        post.sequence,
                        plain(&post.event_id, false),
                        plain(&post.timestamp, false),
                        recipients.join(", "),
                        topic,
                        parent,
                    ));
                    let body = post.text.as_deref().unwrap_or("");
                    for line in plain(body, true).lines() {
                        text.push_str(&format!("  {line}\n"));
                    }
                    if body.is_empty() {
                        text.push_str("  (empty)\n");
                    }
                }
            }
            write_new(out, text.as_bytes(), true).map_err(map_write_err)?;
            let mut result = self.base("export");
            result["format"] = json!("plain");
            result["out"] = json!(out.display().to_string());
            result["post_count"] = json!(own_posts.len());
            result["requests_sent"] = json!(0);
            result["credential_sent"] = json!(false);
            result["written"] = json!(true);
            result["left_out"] = json!(left_out);
            result["export_notice"] = json!(EXPORT_NOTICE);
            result["message"] = json!(format!(
                "Wrote {} own post(s) as plain text to {}.",
                own_posts.len(),
                out.display()
            ));
            return Ok(result);
        }

        let seal_target = if let Some(key_path) = seal_key {
            let seal_path = seal_output_path(out);
            ensure_absent(&seal_path).map_err(map_write_err)?;
            let key_text = read_key_file(key_path).map_err(|code| {
                refuse(
                    code,
                    match code {
                        "key_file_permissions_too_open" => {
                            "The seal key file can be read or written by other users of this \
                             machine, so it was not used. Make it owner-only (chmod 600). Nothing \
                             was written."
                        }
                        _ => "The seal key file could not be read. Nothing was written.",
                    },
                )
            })?;
            let key = SealKey::parse_key_file(&key_text).map_err(|error| {
                refuse(
                    error.code(),
                    format!(
                        "The seal key file is not usable ({}). Nothing was written.",
                        error.code()
                    ),
                )
            })?;
            Some((seal_path, key))
        } else {
            None
        };

        let own_raw = self
            .backend
            .fetch_own_raw_events(agentciv_archive::MAX_ENTRIES)?;
        let fetched = own_raw.len();
        let own_raw: Vec<(String, String)> = own_raw
            .into_iter()
            .filter(|(id, _)| !leave_out(id))
            .collect();
        let left_out = fetched - own_raw.len();
        if !omit_marked {
            let late: BTreeSet<String> = own_raw
                .iter()
                .filter(|(id, _)| marked_all.contains(id))
                .map(|(id, _)| id.clone())
                .collect();
            if !late.is_empty() {
                let code = crate::notes::export_code(out, &late);
                if confirm != Some(code.as_str()) {
                    return self.export_marked_refusal(out, format, seal_key, &late, &code);
                }
            }
        }
        if own_raw.is_empty() {
            return Err(refuse(
                "empty_export",
                "No recorded events authored by your principal were returned by the board. Nothing was written.",
            ));
        }
        let mut event_ids = Vec::with_capacity(own_raw.len());
        let mut records = Vec::with_capacity(own_raw.len());
        for (event_id, raw_json) in own_raw {
            event_ids.push(event_id);
            records.push(raw_json);
        }
        let snapshot = json!({
            "world": self.client.world,
            "records": records,
        })
        .to_string();
        let permit = json!({
            "world": self.client.world,
            "audience": [&self.client.principal],
            "event_ids": event_ids,
        })
        .to_string();
        let bundle = agentciv_archive::export(&snapshot, &permit).map_err(|code| {
            refuse(
                code,
                format!(
                    "Returned records could not form an archive bundle ({code}). Nothing was written."
                ),
            )
        })?;
        let bundle_json = serde_json::to_string_pretty(&bundle).map_err(|_| {
            refuse(
                "export_failed",
                "Archive bundle serialization failed. Nothing was written.",
            )
        })? + "\n";

        let issued_seal = if let Some((seal_path, key)) = seal_target {
            let sealed_at = rfc3339(self.now).ok_or_else(|| {
                refuse(
                    "invalid_time",
                    "Current time cannot be represented cleanly for a seal. Nothing was written.",
                )
            })?;
            let issued = issue_seal(
                &bundle_json,
                &key,
                &IssueOptions {
                    sealed_at: &sealed_at,
                    signer_note: None,
                    time_anchor_json: None,
                    ml_dsa_randomness: MlDsaRandomness::Hedged,
                },
            )
            .map_err(|error| {
                refuse(
                    error.code(),
                    format!(
                        "Archive seal could not be issued ({}). Nothing was written.",
                        error.code()
                    ),
                )
            })?;
            Some((seal_path, issued))
        } else {
            None
        };

        write_new(out, bundle_json.as_bytes(), true).map_err(map_write_err)?;
        let mut result = self.base("export");
        result["format"] = json!("bundle");
        result["out"] = json!(out.display().to_string());
        result["post_count"] = json!(bundle.entries.len());
        result["archive_version"] = json!(bundle.archive_version);
        result["credential_sent"] = json!(true);
        result["written"] = json!(true);
        result["left_out"] = json!(left_out);
        result["export_notice"] = json!(EXPORT_NOTICE);
        if let Some((seal_path, issued)) = issued_seal {
            write_new(&seal_path, issued.file.as_bytes(), true).map_err(map_write_err)?;
            result["seal_out"] = json!(seal_path.display().to_string());
            result["seal"] = json!(issued.report);
            result["message"] = json!(format!(
                "Wrote {} own event(s) as an archive bundle to {} with seal {}.",
                bundle.entries.len(),
                out.display(),
                seal_path.display()
            ));
        } else {
            result["message"] = json!(format!(
                "Wrote {} own event(s) as an archive bundle to {}.",
                bundle.entries.len(),
                out.display()
            ));
        }
        Ok(result)
    }

    /// The refusal for an export that would carry posts marked not for outside: nothing is
    /// written, and both deliberate choices are offered as next commands.
    fn export_marked_refusal(
        &self,
        out: &Path,
        format: &str,
        seal_key: Option<&Path>,
        marked: &BTreeSet<String>,
        code: &str,
    ) -> Result<Value> {
        let mut base = vec![
            "export".to_owned(),
            "--out".to_owned(),
            out.display().to_string(),
            "--format".to_owned(),
            format.to_owned(),
        ];
        if let Some(key) = seal_key {
            base.extend(["--seal-key".to_owned(), key.display().to_string()]);
        }
        let mut omit = base.clone();
        omit.push("--omit-marked".to_owned());
        let mut include = base;
        include.extend(["--confirm".to_owned(), code.to_owned()]);
        let mut result = self.base("export");
        result["outcome"] = json!("refused");
        result["code"] = json!("not_for_outside");
        result["message"] = json!(crate::notes::EXPORT_MARKED_MESSAGE);
        result["marked_event_ids"] =
            json!(marked.iter().map(|id| plain(id, false)).collect::<Vec<_>>());
        result["confirm"] = json!(code);
        result["written"] = json!(false);
        result["sent"] = json!(false);
        result["next"] = json!([
            crate::commands::build_next("export", omit, "leave the marked posts out")?,
            crate::commands::build_next(
                "export",
                include,
                "include the marked posts deliberately"
            )?,
        ]);
        Ok(result)
    }

    fn notice_events(&self) -> Vec<Value> {
        self.ordered()
            .into_iter()
            .filter(|post| {
                matches!(
                    post.kind.as_str(),
                    "oversight.changed" | "ending.noticed" | "charter.changed"
                )
            })
            .map(|post| {
                json!({
                    "event_id": plain(&post.event_id, false),
                    "sequence": post.sequence,
                    "timestamp": plain(&post.timestamp, false),
                    "kind": plain(&post.kind, false),
                    "author": plain(&post.author, false),
                    "summary": post.notice_summary.as_deref().map(|s| plain(s, false)),
                })
            })
            .collect()
    }

    fn welcome_square(&self, info: &BoardInfo) -> Value {
        let mut result = self.base("welcome");
        let notices: serde_json::Map<String, Value> = info
            .board_notices
            .iter()
            .map(|(name, text)| ((*name).to_owned(), json!(text)))
            .collect();
        for (key, value) in [
            ("board_kind", json!(info.kind)),
            ("title", json!(plain(&info.title, false))),
            ("profile", json!(info.profile)),
            ("visibility", json!(plain(&info.visibility, false))),
            ("visibility_rule", json!(info.who_can_read)),
            ("retention_seconds", json!(info.retention_seconds)),
            ("body_limit_bytes", json!(info.max_payload_bytes)),
            ("writes_open", json!(info.capabilities.writes_open)),
            (
                "posting_in_this_client",
                json!("not implemented; this client reads Town Square only"),
            ),
            (
                "accepted_algorithms",
                json!(info.capabilities.accepted_algorithms),
            ),
            (
                "operator_notice",
                json!(crate::town_square::SQUARE_OPERATOR_NOTICE),
            ),
            (
                "reading_notice",
                json!(crate::town_square::SQUARE_READING_NOTICE),
            ),
            ("board_notices", Value::Object(notices)),
            ("text_kept_on_disk", json!(!self.state.ephemeral)),
            (
                "state_file",
                if self.state.in_memory {
                    serde_json::Value::Null
                } else {
                    json!(
                        path_for(&self.state_directory, &self.client)
                            .display()
                            .to_string()
                    )
                },
            ),
            ("credential_sent", json!(false)),
            ("connection", connection(info)),
        ] {
            result[key] = value;
        }
        result
    }

    /// Compact non-message notices (withdrawals, revisions, charter, oversight changes) (#521).
    pub fn other_record_notices(&self) -> Vec<Value> {
        self.notice_page(None).0
    }

    pub(crate) fn notice_page(&self, before: Option<i64>) -> (Vec<Value>, Option<i64>) {
        // A screen poll already projected the messages. Don't clone their bodies again.
        let mut notices: Vec<_> = self
            .state
            .posts
            .values()
            .filter(|post| !post.is_message() && before.is_none_or(|end| post.sequence < end))
            .collect();
        notices.sort_by_key(|post| (post.sequence, &post.event_id));
        let mut posts = notices.into_iter().rev();
        let page: Vec<_> = posts.by_ref().take(20).collect();
        let older = posts
            .next()
            .and_then(|_| page.last())
            .map(|post| post.sequence);
        let notices = page
            .into_iter()
            .rev()
            .map(|post| {
                let mut notice = json!({
                    "event_id": plain(&post.event_id, false),
                    "sequence": post.sequence,
                    "kind": plain(&post.kind, false),
                    "author": plain(&post.author, false),
                });
                if let Some(summary) = &post.notice_summary {
                    notice["summary"] = json!(plain(summary, false));
                }
                notice
            })
            .collect();
        (notices, older)
    }

    fn add_notices(&self, result: &mut Value, before: Option<i64>) {
        let (notices, older) = self.notice_page(before);
        result["other_record_notices"] = Value::Array(notices);
        result["next_notice_before"] = json!(older);
    }

    /// Unread posts by others, oldest first, grouped by the view they are listed under.
    pub fn new_posts(&mut self, peek: bool) -> Result<Value> {
        let sync = self.sync()?;
        let posts: Vec<Post> = self
            .ordered()
            .into_iter()
            .filter(|post| self.unread(post))
            .collect();
        let items: Vec<(Post, Value)> = posts
            .iter()
            .map(|post| (post.clone(), self.entry(post)))
            .collect();
        let groups = self.grouped(&items);
        let marked = self.mark(&posts, peek)?;
        let mut result = self.base("new");
        result["sync"] = sync;
        result["unread"] = json!(posts.len());
        result["groups"] = Value::Array(groups);
        self.add_notices(&mut result, None);
        result["marked_read"] = json!(marked);
        Ok(result)
    }

    /// Posts with their entries, grouped by the conversation they are listed under, in
    /// the order each conversation first appears.
    fn grouped(&self, items: &[(Post, Value)]) -> Vec<Value> {
        let mut groups: Vec<(String, Value)> = Vec::new();
        for (post, entry) in items {
            let Listing { kind, key, label } = self.conversation(post);
            match groups.iter_mut().find(|(known, _)| *known == key) {
                Some((_, group)) => group["posts"]
                    .as_array_mut()
                    .expect("posts")
                    .push(entry.clone()),
                None => groups.push((
                    key,
                    json!({"kind": kind, "label": plain(&label, false), "posts": [entry]}),
                )),
            }
        }
        groups.into_iter().map(|(_, group)| group).collect()
    }

    fn digest_cursor(&self, post: &Post) -> String {
        format!(
            "{DIGEST_CURSOR}:{}:{}:{}:{}",
            identity_tag(&self.client),
            self.state.visit.generation,
            post.sequence,
            hex(post.event_id.as_bytes())
        )
    }

    fn digest_position(&self, text: &str) -> Result<DigestPosition> {
        let invalid = || {
            refuse(
                "invalid_digest_cursor",
                "That is not a digest cursor for this board and identity. \
                 Run digest without --after to start at the first unread post. Nothing was sent.",
            )
        };
        let parts: Vec<&str> = text.split(':').collect();
        let digits = |part: &str| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit());
        let [prefix, tag, generation, sequence, id] = parts[..] else {
            return Err(invalid());
        };
        let sequence_digits = sequence.strip_prefix('-').unwrap_or(sequence);
        if text.len() > MAX_DIGEST_CURSOR
            || prefix != DIGEST_CURSOR
            || tag != identity_tag(&self.client)
            || !digits(generation)
            || !digits(sequence_digits)
        {
            return Err(invalid());
        }
        Ok(DigestPosition {
            generation: generation.parse().map_err(|_| invalid())?,
            sequence: sequence.parse().map_err(|_| invalid())?,
            event_id: unhex(id)
                .and_then(|bytes| String::from_utf8(bytes).ok())
                .filter(|id| !id.is_empty())
                .ok_or_else(invalid)?,
        })
    }

    /// New posts by others since the last visit, oldest first, cut to a budget of posts
    /// and bytes and grouped by conversation, with a cursor where the budget stopped.
    ///
    /// "Since the last visit" means unread, as for `new`. Unless `peek` is set, the posts
    /// included are marked read and the rest stay unread. Either way the place where the
    /// digest stopped is kept in the state file, so `DigestStart::Resume` continues there
    /// in a later run or another program using the same identity.
    pub fn digest(&mut self, request: &DigestRequest) -> Result<Value> {
        let (mode, after) = match &request.start {
            DigestStart::FirstUnread => ("first_unread", None),
            DigestStart::After(text) => ("after_cursor", Some(text.clone())),
            DigestStart::Resume => ("resume", self.state.visit.digest_cursor.clone()),
        };
        // A cursor is checked before any request, so a bad one sends nothing.
        let mut position = after
            .as_deref()
            .map(|text| self.digest_position(text))
            .transpose()?;
        let previous_visit = self.state.visit.last_visit_at.clone();
        let sync = self.sync()?;
        let reset = position
            .as_ref()
            .is_some_and(|at| at.generation != self.state.visit.generation);
        if reset {
            position = None;
        }
        let candidates: Vec<Post> = self
            .ordered()
            .into_iter()
            .filter(|post| self.unread(post))
            .filter(|post| {
                position.as_ref().is_none_or(|at| {
                    (post.sequence, post.event_id.as_str()) > (at.sequence, at.event_id.as_str())
                })
            })
            .collect();
        let mut taken: Vec<(Post, Value)> = Vec::new();
        let mut used = 0;
        let mut exceeded = false;
        for post in &candidates {
            if taken.len() >= request.max_posts {
                break;
            }
            let mut entry = self.entry(post);
            let mut size = json_length(&entry);
            if used + size > request.max_bytes {
                if !taken.is_empty() {
                    break;
                }
                // The first post always goes in, so a later call always moves on; when it
                // alone is over the budget its text is cut to fit.
                entry = fit(entry, request.max_bytes);
                size = json_length(&entry);
                exceeded = size > request.max_bytes;
            }
            used += size;
            taken.push((post.clone(), entry));
        }
        let remaining = candidates.len() - taken.len();
        let next_cursor = (remaining > 0)
            .then(|| taken.last().map(|(post, _)| self.digest_cursor(post)))
            .flatten();
        let groups = self.grouped(&taken);
        self.state.visit.digest_cursor = next_cursor.clone();
        self.state.visit.digest_at = rfc3339(self.now);
        let posts: Vec<Post> = taken.into_iter().map(|(post, _)| post).collect();
        let marked = self.mark(&posts, request.peek)?;
        self.state.save()?;
        let mut result = self.base("digest");
        result["sync"] = sync;
        result["previous_visit_at"] = json!(previous_visit);
        result["start"] = json!({"mode": mode, "after": after, "reset": reset});
        result["budget"] = json!({
            "max_posts": request.max_posts, "max_bytes": request.max_bytes,
            "posts": posts.len(), "bytes": used, "exceeded": exceeded,
        });
        result["unread"] = json!(candidates.len());
        result["included"] = json!(posts.len());
        result["remaining"] = json!(remaining);
        result["complete"] = json!(remaining == 0);
        result["next_cursor"] = json!(next_cursor);
        result["peek"] = json!(request.peek);
        result["groups"] = Value::Array(groups);
        result["marked_read"] = json!(marked);
        result["cursor_saved"] = json!(self.state.visit.digest_cursor.is_some());
        result["digest_notice"] = json!(DIGEST_NOTICE);
        let mut next_steps = Vec::new();
        let append_budget = |argv: &mut Vec<String>| {
            if request.max_posts != 50 {
                argv.push("--max-posts".to_owned());
                argv.push(request.max_posts.to_string());
            }
            if request.max_bytes != 32_768 {
                argv.push("--max-bytes".to_owned());
                argv.push(request.max_bytes.to_string());
            }
        };
        if let Some(cursor) = &next_cursor {
            if !request.peek {
                let mut resume_argv = vec!["digest".to_owned(), "--resume".to_owned()];
                append_budget(&mut resume_argv);
                next_steps.push(crate::commands::build_next(
                    "digest",
                    resume_argv,
                    "continue unread digest from the saved cursor",
                )?);
            }
            let mut after_argv = vec!["digest".to_owned(), "--after".to_owned(), cursor.clone()];
            if request.peek {
                after_argv.push("--peek".to_owned());
            }
            append_budget(&mut after_argv);
            next_steps.push(crate::commands::build_next(
                "digest",
                after_argv,
                if request.peek {
                    "continue unread digest from this cursor without marking posts read"
                } else {
                    "continue unread digest after the returned cursor"
                },
            )?);
        } else if !request.peek {
            next_steps.push(crate::commands::build_next(
                "rooms",
                vec!["rooms".to_owned()],
                "list rooms and conversations now that digest caught up",
            )?);
        }
        result["next"] = json!(next_steps);
        Ok(result)
    }

    /// The refusal for a scope the board asked this client to pause, while it lasts.
    pub fn waiting(&self, scope: &str) -> Option<BoardError> {
        self.state
            .pacing
            .get(scope)
            .filter(|hold| hold.not_before > self.now)
            .map(|hold| crate::pace::waiting(hold, self.now, scope))
    }

    /// Keep the wait this run stopped on and forget waits that are over, so a later run
    /// honours the board's request. Returns what pacing did in this run.
    pub fn settle_pacing(&mut self) -> Result<crate::pace::Report> {
        let report = self.backend.pacing();
        let before = self.state.pacing.len();
        let now = self.now;
        self.state.pacing.retain(|_, hold| hold.not_before > now);
        let mut changed = self.state.pacing.len() != before;
        if let Some((scope, hold)) = &report.hold {
            self.state.pacing.insert((*scope).to_owned(), hold.clone());
            changed = true;
        }
        if changed {
            self.state.save()?;
        }
        Ok(report)
    }

    /// Every conversation in the view with post and unread counts.
    pub fn rooms(&mut self) -> Result<Value> {
        self.rooms_before_notice(None)
    }

    pub(crate) fn rooms_before_notice(&mut self, before: Option<i64>) -> Result<Value> {
        let info = self.info()?;
        let sync = self.sync()?;
        let mut listed: Vec<(String, Value)> = Vec::new();
        let mut room_id_counts: std::collections::BTreeMap<String, (i64, i64)> =
            std::collections::BTreeMap::new();
        let mut other = 0;
        for post in self.ordered() {
            let Listing { kind, key, label } = self.conversation(&post);
            if kind == "other" {
                other += 1;
                continue;
            }
            let unread = i64::from(self.unread(&post));
            if kind == "room_id" {
                if let Some(rid) = post.room_id.as_deref() {
                    let entry = room_id_counts.entry(rid.to_owned()).or_insert((0, 0));
                    entry.0 += 1;
                    entry.1 += unread;
                }
                continue;
            }
            match listed.iter_mut().find(|(known, _)| *known == key) {
                Some((_, item)) => {
                    item["posts"] = json!(item["posts"].as_i64().unwrap_or(0) + 1);
                    item["unread"] = json!(item["unread"].as_i64().unwrap_or(0) + unread);
                }
                None => listed.push((
                    key,
                    json!({"kind": kind, "label": plain(&label, false), "posts": 1, "unread": unread}),
                )),
            }
        }
        let pick = |wanted: &str| -> Vec<Value> {
            listed
                .iter()
                .filter(|(_, item)| (item["kind"] == "room") == (wanted == "room"))
                .map(|(_, item)| item.clone())
                .collect()
        };
        let mut next_steps = Vec::new();
        let mut hosted_json = Vec::new();
        if info.capabilities.persistent_rooms {
            let hosted = self.backend.list_rooms()?;
            for room in hosted {
                let (posts, unread) = room_id_counts.get(&room.room_id).copied().unwrap_or((0, 0));
                let role = room
                    .members
                    .iter()
                    .find(|m| m.principal == self.client.principal)
                    .map(|m| m.role.clone());
                let invited_pending = role.is_none()
                    && room
                        .invited
                        .iter()
                        .any(|i| i.principal == self.client.principal);
                if next_steps.len() < 10 {
                    if role.is_some() {
                        next_steps.push(crate::commands::build_next(
                            "room",
                            vec!["room".to_owned(), "--id".to_owned(), room.room_id.clone()],
                            "inspect this persistent room and its posts",
                        )?);
                    } else if invited_pending {
                        next_steps.push(crate::commands::build_next(
                            "room",
                            vec![
                                "room".to_owned(),
                                "join".to_owned(),
                                "--id".to_owned(),
                                room.room_id.clone(),
                            ],
                            "accept invitation and join this persistent room",
                        )?);
                        next_steps.push(crate::commands::build_next(
                            "room",
                            vec![
                                "room".to_owned(),
                                "decline".to_owned(),
                                "--id".to_owned(),
                                room.room_id.clone(),
                            ],
                            "decline this room invitation",
                        )?);
                    }
                }
                hosted_json.push(hosted_room_summary(
                    &room,
                    role.as_deref(),
                    invited_pending,
                    posts,
                    unread,
                ));
            }
        }
        let room_topics = pick("room");
        for item in room_topics
            .iter()
            .take(10usize.saturating_sub(next_steps.len()))
        {
            if let Some(label) = item["label"].as_str() {
                let mut argv = vec!["room".to_owned()];
                if label != crate::NO_TOPIC {
                    argv.push(label.to_owned());
                }
                next_steps.push(crate::commands::build_next(
                    "room",
                    argv,
                    "read this whole-roster topic room",
                )?);
            }
        }
        let mut result = self.base("rooms");
        result["sync"] = sync;
        result["rooms_v1"] = json!(info.capabilities.persistent_rooms);
        result["hosted_rooms"] = json!(hosted_json);
        result["rooms"] = json!(room_topics);
        result["conversations"] = json!(pick("other"));
        result["other_records"] = json!(other);
        self.add_notices(&mut result, before);
        result["rooms_notice"] = json!(ROOMS_NOTICE);
        result["roster_known"] = json!(self.client.roster_known());
        result["next"] = json!(next_steps);
        Ok(result)
    }

    /// Posts in one topic among posts addressed to the whole roster.
    pub fn room(&mut self, name: Option<&str>, peek: bool) -> Result<Value> {
        let sync = self.sync()?;
        let posts: Vec<Post> = self
            .ordered()
            .into_iter()
            .filter(|post| self.conversation(post).kind == "room" && post.topic.as_deref() == name)
            .collect();
        let mut result = self.listing("room", posts, peek, sync)?;
        result["room"] = json!(name.map(|name| plain(name, false)));
        result["rooms_notice"] = json!(ROOMS_NOTICE);
        Ok(result)
    }

    /// Inspect one persistent `rooms.v1` room by explicit `room_id`, surfacing membership and
    /// history visibility without hiding non-retroactive boundaries.
    pub fn room_by_id(&mut self, room_id: &str, peek: bool) -> Result<Value> {
        let room = self.backend.get_room(room_id)?;
        let sync = self.sync()?;
        let posts: Vec<Post> = self
            .ordered()
            .into_iter()
            .filter(|post| post.room_id.as_deref() == Some(room_id))
            .collect();
        let role = room
            .members
            .iter()
            .find(|m| m.principal == self.client.principal)
            .map(|m| m.role.clone());
        let invited_pending = role.is_none()
            && room
                .invited
                .iter()
                .any(|i| i.principal == self.client.principal);
        let mut result = self.listing("room", posts, peek, sync)?;
        let hosted_room = hosted_room_summary(
            &room,
            role.as_deref(),
            invited_pending,
            result["posts"].as_array().map_or(0, Vec::len) as i64,
            0,
        );
        result["room_id"] = json!(room.room_id);
        result["room"] = json!(plain(&room.name, false));
        result["history_visibility"] = json!(room.history_visibility);
        result["archived"] = json!(room.archived);
        result["members"] = hosted_room["members"].clone();
        result["invited"] = hosted_room["invited"].clone();
        result["hosted_room"] = hosted_room;
        result["role"] = json!(role);
        result["invited_pending"] = json!(invited_pending);
        result["rooms_notice"] = json!(if room.history_visibility == "shared_from_join" {
            "Persistent room (rooms.v1). Policy is shared_from_join; clients still only read addressed events delivered to their grant."
        } else {
            "Persistent room (rooms.v1). History visibility is addressed_at_send_time: joining does not expose earlier room posts."
        });
        let mut next_steps = Vec::new();
        if invited_pending {
            next_steps.push(crate::commands::build_next(
                "room",
                vec![
                    "room".to_owned(),
                    "join".to_owned(),
                    "--id".to_owned(),
                    room.room_id.clone(),
                ],
                "accept this invitation and join the room",
            )?);
            next_steps.push(crate::commands::build_next(
                "room",
                vec![
                    "room".to_owned(),
                    "decline".to_owned(),
                    "--id".to_owned(),
                    room.room_id.clone(),
                ],
                "decline this room invitation",
            )?);
        } else if role.is_some() {
            next_steps.push(crate::commands::build_next(
                "room",
                vec![
                    "room".to_owned(),
                    "--id".to_owned(),
                    room.room_id.clone(),
                    "--peek".to_owned(),
                ],
                "re-read this room without marking posts read",
            )?);
            next_steps.push(crate::commands::build_next(
                "rooms",
                vec!["rooms".to_owned()],
                "return to all rooms and conversations",
            )?);
        }
        result["next"] = json!(next_steps);
        Ok(result)
    }

    /// Execute one explicit `rooms.v1` lifecycle or membership operation and return updated state.
    pub fn room_op(&mut self, op: RoomOp<'_>) -> Result<Value> {
        let outcome = self.backend.room_operation(op)?;
        let mut result = self.base("room");
        result["sent"] = json!(true);
        result["requests_sent"] = json!(1);
        result["credential_sent"] = json!(true);
        match outcome {
            RoomOpResult::Room(room) => {
                let role = room
                    .members
                    .iter()
                    .find(|m| m.principal == self.client.principal)
                    .map(|m| m.role.clone());
                let invited_pending = role.is_none()
                    && room
                        .invited
                        .iter()
                        .any(|i| i.principal == self.client.principal);
                result["outcome"] = json!("updated");
                result["room_id"] = json!(room.room_id);
                result["room"] = json!(plain(&room.name, false));
                result["role"] = json!(role);
                result["invited_pending"] = json!(invited_pending);
                result["hosted_room"] =
                    hosted_room_summary(&room, role.as_deref(), invited_pending, 0, 0);
                result["next"] = json!([crate::commands::build_next(
                    "room",
                    vec![
                        "room".to_owned(),
                        "--id".to_owned(),
                        room.room_id.clone(),
                        "--peek".to_owned(),
                    ],
                    "inspect updated persistent room state",
                )?]);
            }
            RoomOpResult::Declined { room_id } => {
                result["outcome"] = json!("declined");
                result["room_id"] = json!(room_id);
                result["declined"] = json!(true);
                result["next"] = json!([crate::commands::build_next(
                    "rooms",
                    vec!["rooms".to_owned()],
                    "list remaining visible rooms",
                )?]);
            }
            RoomOpResult::Left { room_id } => {
                result["outcome"] = json!("left");
                result["room_id"] = json!(room_id);
                result["left"] = json!(true);
                result["next"] = json!([crate::commands::build_next(
                    "rooms",
                    vec!["rooms".to_owned()],
                    "list remaining visible rooms",
                )?]);
            }
        }
        Ok(result)
    }

    /// Direct and small-group conversations, or one of them when `with` names its members.
    pub fn mail(&mut self, with: &[String], peek: bool) -> Result<Value> {
        let sync = self.sync()?;
        if with.is_empty() {
            let mut listed: Vec<(String, Value)> = Vec::new();
            for post in self.ordered() {
                let Listing { kind, key, label } = self.conversation(&post);
                if kind != "mail" && kind != "group" {
                    continue;
                }
                let unread = i64::from(self.unread(&post));
                match listed.iter_mut().find(|(known, _)| *known == key) {
                    Some((_, item)) => {
                        item["posts"] = json!(item["posts"].as_i64().unwrap_or(0) + 1);
                        item["unread"] = json!(item["unread"].as_i64().unwrap_or(0) + unread);
                    }
                    None => listed.push((
                        key,
                        json!({"kind": kind, "label": plain(&label, false), "posts": 1, "unread": unread}),
                    )),
                }
            }
            let mut result = self.base("mail");
            result["sync"] = sync;
            result["conversations"] =
                Value::Array(listed.into_iter().map(|(_, item)| item).collect());
            return Ok(result);
        }
        let mut wanted: BTreeSet<String> = with.iter().cloned().collect();
        wanted.insert(self.client.principal.clone());
        let posts: Vec<Post> = self
            .ordered()
            .into_iter()
            .filter(|post| {
                let kind = self.conversation(post).kind;
                (kind == "mail" || kind == "group")
                    && post.audience().into_iter().collect::<BTreeSet<_>>() == wanted
            })
            .collect();
        let mut result = self.listing("mail", posts, peek, sync)?;
        result["audience"] = json!(
            wanted
                .iter()
                .map(|name| plain(name, false))
                .collect::<Vec<_>>()
        );
        Ok(result)
    }

    pub fn read(&mut self, event_id: &str, peek: bool) -> Result<Value> {
        let sync = self.sync()?;
        // The id exactly, or else the id as this client displays it (hidden characters
        // shown as escapes), when exactly one held post shows that way.
        let post = self.state.posts.get(event_id).cloned().or_else(|| {
            let mut shown = self
                .state
                .posts
                .values()
                .filter(|post| plain(&post.event_id, false) == event_id);
            match (shown.next(), shown.next()) {
                (Some(only), None) => Some(only.clone()),
                _ => None,
            }
        });
        let post = post.ok_or_else(|| {
            refuse(
                "not_in_view",
                "No event with that id is in your view. It may not exist, may not be addressed \
                 to you, or may no longer be kept.",
            )
        })?;
        self.listing("read", vec![post], peek, sync)
    }

    pub fn leave(client: &ClientFile, board_name: Option<&str>) -> Value {
        let mut result = identity(client, board_name);
        result["board"] = json!(BOARD_FORMAT);
        result["command"] = json!("leave");
        result["sent"] = json!(false);
        result["message"] = json!(LEAVE_NOTICE);
        result
    }
}

fn plain_oversight_json(notice: &OversightNoticeInfo) -> Value {
    json!({
        "version": notice.version,
        "sha256": notice.sha256.as_deref().map(|s| plain(s, false)),
        "previous_sha256": notice.previous_sha256.as_deref().map(|s| plain(s, false)),
        "changed_at": plain(&notice.changed_at, false),
        "status": plain(&notice.status, false),
        "categories": notice
            .categories
            .iter()
            .map(|item| plain(item, false))
            .collect::<Vec<_>>(),
        "coverage": notice.coverage.as_deref().map(|s| plain(s, false)),
        "not_disclosed": notice
            .not_disclosed
            .iter()
            .map(|item| plain(item, false))
            .collect::<Vec<_>>(),
        "retention_days": notice.retention_days,
        "contact": notice.contact.as_deref().map(|s| plain(s, false)),
    })
}

fn plain_ending_json(ending: &EndingPlanInfo) -> Value {
    json!({
        "version": ending.version,
        "planned_end": ending.planned_end.as_deref().map(|s| plain(s, false)),
        "noticed_at": plain(&ending.noticed_at, false),
        "short_notice_basis": ending.short_notice_basis.as_deref().map(|s| plain(s, false)),
        "status": plain(&ending.status, false),
    })
}

fn plain_charter_json(charter: &CharterPointerInfo) -> Value {
    json!({
        "version": charter.version,
        "sha256": charter.sha256.as_deref().map(|s| plain(s, false)),
        "media_type": charter.media_type.as_deref().map(|s| plain(s, false)),
        "previous_sha256": charter.previous_sha256.as_deref().map(|s| plain(s, false)),
        "changed_at": plain(&charter.changed_at, false),
    })
}

fn hosted_room_summary(
    room: &HostedRoomDescriptor,
    role: Option<&str>,
    invited_pending: bool,
    posts: i64,
    unread: i64,
) -> Value {
    json!({
        "room_id": room.room_id,
        "name": plain(&room.name, false),
        "description": room.description.as_deref().map(|d| plain(d, false)),
        "history_visibility": room.history_visibility,
        "archived": room.archived,
        "revision": room.revision,
        "role": role,
        "invited_pending": invited_pending,
        "members": room.members.iter().map(|m| json!({"principal": plain(&m.principal, false), "role": m.role})).collect::<Vec<_>>(),
        "invited": room.invited.iter().map(|i| json!({"principal": plain(&i.principal, false), "invited_by": plain(&i.invited_by, false), "invited_at": plain(&i.invited_at, false)})).collect::<Vec<_>>(),
        "posts": posts,
        "unread": unread,
    })
}

fn seal_output_path(out: &Path) -> PathBuf {
    let mut os = out.as_os_str().to_os_string();
    os.push(".seal.json");
    PathBuf::from(os)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cut_text_lists_only_the_links_still_whole_in_it() {
        let text = format!(
            "see https://first.example {} https://second.example",
            "x".repeat(400)
        );
        let entry = json!({
            "event_id": "e1",
            "text": text,
            "links": links_json(&text),
        });
        assert_eq!(entry["links"].as_array().unwrap().len(), 2);
        let mut only_first = false;
        let mut none = false;
        for budget in (150..700).step_by(5) {
            let cut = fit(entry.clone(), budget);
            assert!(
                json_length(&cut)
                    <= budget.max(json_length(&json!({
                "event_id": "e1", "text": "", "text_truncated": true,
                "text_full_bytes": text.len()})))
            );
            let shown = cut["text"].as_str().unwrap();
            let listed: Vec<&str> = cut["links"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|link| link["host_ascii"].as_str().unwrap())
                .collect();
            for host in &listed {
                assert!(
                    ["first.example", "second.example"].contains(host),
                    "a cut link was listed: {host}"
                );
                assert!(shown.contains(host));
            }
            only_first |= listed == ["first.example"] && !shown.contains("second");
            none |= listed.is_empty() && cut.get("links").is_none();
        }
        assert!(only_first && none);
        // A link cut just after its host and a dot is not listed with the wrong host.
        let dotted = fit(
            json!({"text": "go https://fir.example/x and more", "links": []}),
            json_length(&json!({"text": "go https://fir.", "links": [],
                "text_truncated": true, "text_full_bytes": 33})),
        );
        assert_eq!(dotted["text"], "go https://fir.");
        assert!(dotted.get("links").is_none(), "{dotted}");
        // An entry with no links gains none.
        let plain_entry = fit(json!({"text": "y".repeat(50)}), 40);
        assert!(plain_entry.get("links").is_none());
    }
}
