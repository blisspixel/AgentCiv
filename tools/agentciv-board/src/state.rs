//! The private reading state: one file for each origin, world and principal. It never
//! holds the token.

use crate::client::ClientFile;
use crate::{BoardError, MESSAGE_KIND, refuse};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

pub const STATE_FORMAT: &str = "agentciv-board-state/0.4-draft";
/// Write this version only when there are additional unsent conversations.
const WITH_DRAFTS: &str = "agentciv-board-state/0.5-draft";
const WITH_REPLIES: &str = "agentciv-board-state/0.6-draft";
const WITH_RECEIPTS: &str = "agentciv-board-state/0.7-draft";
const MAX_RECEIPTS: usize = 32;

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Receipt {
    pub message_id: String,
    pub event_id: String,
    pub sequence: i64,
}

impl Receipt {
    fn valid(&self, token: &str) -> bool {
        (0..=9_007_199_254_740_991).contains(&self.sequence)
            && [&self.message_id, &self.event_id].iter().all(|id| {
                crate::text::clean_line(id, 1024) && (token.is_empty() || !id.contains(token))
            })
    }
}

/// The last format without a summary for an interrupted rebuild.
pub const STATE_FORMAT_V3: &str = "agentciv-board-state/0.3-draft";
const ADDED_IN_V4: [&str; 2] = ["resync_reason", "resync_changed"];
/// The phase 1 format. Its posts lack the expiry, state and key fields, which read as
/// absent, so a file in this format is upgraded in place on its next save.
pub const STATE_FORMAT_V1: &str = "agentciv-board-state/0.1-draft";
/// The phase 2 and 3 format. It lacks `visit` and `pacing`, which read as empty, so a file
/// in this format is upgraded in place on its next save too.
pub const STATE_FORMAT_V2: &str = "agentciv-board-state/0.2-draft";
/// Members a file in an older format never held. An older file that carries one was not
/// written by an older client and is refused.
const ADDED_IN_V3: [&str; 2] = ["visit", "pacing"];
pub const MAX_STATE_BYTES: usize = 16 * 1024 * 1024;

#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub struct Post {
    pub event_id: String,
    pub sequence: i64,
    pub timestamp: String,
    pub kind: String,
    pub author: String,
    pub message_id: Option<String>,
    pub to: Vec<String>,
    pub topic: Option<String>,
    pub re: Option<String>,
    pub text: Option<String>,
    /// When the board says this post expires (RFC 3339), on a board with per-post expiry.
    #[serde(default)]
    pub expires_at: Option<String>,
    /// The board's word for the post's state, such as `live`, on a board that removes posts.
    #[serde(default)]
    pub state: Option<String>,
    /// The id of the key that signed the post, on a board with signed authorship.
    #[serde(default)]
    pub author_key_id: Option<String>,
    /// The display tag the board shows for the author (`handle#short_fp` on Town Square).
    /// Self-declared and unverified.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub handle: Option<String>,
    /// The signature algorithm the board names for the author key.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub author_alg: Option<String>,
    /// Why the text is not shown, for example `over_board_limit`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub withheld: Option<String>,
    /// Short non-message summary for operator notices (`oversight.changed`, `ending.noticed`, `charter.changed`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notice_summary: Option<String>,
    /// Explicit persistent room id (`rooms.v1`) carried on message body, if present.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub room_id: Option<String>,
}

/// One author key this client has seen, on a board with signed authorship. It holds no
/// post text: only the key id (the map key), the handle and when it was seen.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct KeySeen {
    /// The handle this key first arrived with. Self-declared and unverified.
    pub handle: String,
    /// Other handles the same key arrived with later, which the board's contract forbids.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub other_handles: Vec<String>,
    pub alg: Option<String>,
    pub first_seen: String,
    pub last_seen: String,
    /// Order of first sight, so "seen before" does not depend on clock resolution.
    pub order: u64,
}

impl Post {
    pub fn is_message(&self) -> bool {
        self.kind == MESSAGE_KIND
    }

    /// The author followed by each recipient once, in order.
    pub fn audience(&self) -> Vec<String> {
        let mut names = vec![self.author.clone()];
        for item in &self.to {
            if !names.contains(item) {
                names.push(item.clone());
            }
        }
        names
    }
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Condition {
    pub sha256: String,
    pub cursor: String,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct Pending {
    /// Explicitly resumed words require approval bound to a newly prepared id.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub renewed: bool,
    pub code: String,
    pub id: String,
    pub request_utf8: String,
    /// `draft`, `uncertain` or `conflict`.
    pub status: String,
    pub condition: Option<Condition>,
    pub view: serde_json::Value,
}

impl Pending {
    pub(crate) fn review_id(&self) -> &str {
        if self.renewed { &self.id } else { "" }
    }
}

/// Where this identity's reading stands, for a later session or another program using
/// the same identity and state directory.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Visit {
    /// When a read of the board last completed (RFC 3339).
    pub last_visit_at: Option<String>,
    /// When this client last marked a post read (RFC 3339).
    pub last_read_at: Option<String>,
    /// Where the last `digest` stopped on its budget, or `None` when it finished.
    pub digest_cursor: Option<String>,
    /// When the last `digest` ran (RFC 3339).
    pub digest_at: Option<String>,
    /// Counts each time the whole view was read again, so a digest cursor from before a
    /// re-read is recognised and never trusted to skip posts.
    pub generation: u64,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct State {
    pub format: String,
    pub origin: String,
    pub world: String,
    pub principal: String,
    pub cursor: Option<String>,
    /// `prefix` when the saved cursor came from a prefix validating read, else `base`.
    pub cursor_mode: String,
    pub prefix_sha256: Option<String>,
    pub resync_pending: bool,
    // Retained only while rebuilding a Commons view. Never save an old body
    // in a second place to compare pages after an interruption.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resync_reason: Option<String>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub resync_changed: BTreeSet<String>,
    pub seen: BTreeSet<String>,
    pub read: BTreeSet<String>,
    pub posts: BTreeMap<String, Post>,
    pub pending: Option<Pending>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    receipts: Vec<Receipt>,
    /// Parked words and readers only. Only pending can carry a send attempt.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub drafts: BTreeMap<String, crate::post::DraftInput>,
    /// Author keys seen on a board with signed authorship, by key id.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub keys: BTreeMap<String, KeySeen>,
    #[serde(default)]
    pub visit: Visit,
    /// Waits the board asked for and this client did not sit out, by scope (`read` or
    /// `write`). Nothing in that scope is sent before `not_before`.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub pacing: BTreeMap<String, crate::pace::Hold>,
    #[serde(skip)]
    pub path: PathBuf,
    #[serde(skip)]
    observed: Cell<Option<[u8; 32]>>,
    /// When set, nothing is read from or written to disk (used by the built-in offline demo).
    #[serde(skip)]
    pub in_memory: bool,
    /// When set, no post and no reading position is written to disk: only ids already
    /// seen and read, and the key record. Town Square uses this unless the visitor asks
    /// to keep text.
    #[serde(skip)]
    pub ephemeral: bool,
}

pub fn default_directory() -> PathBuf {
    if let Some(directory) = std::env::var_os("AGENTCIV_BOARD_STATE_DIR").filter(|v| !v.is_empty())
    {
        return PathBuf::from(directory);
    }
    if cfg!(windows)
        && let Some(local) = std::env::var_os("LOCALAPPDATA").filter(|v| !v.is_empty())
    {
        return PathBuf::from(local).join("AgentCiv-board");
    }
    let home = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" })
        .filter(|v| !v.is_empty())
        .map_or_else(|| PathBuf::from("."), PathBuf::from);
    home.join(".agentciv-board")
}

/// The first `bytes` of the SHA-256 of origin, world and principal, in hex.
fn identity_hex(client: &ClientFile, bytes: usize) -> String {
    Sha256::digest(format!("{}\n{}\n{}", client.origin, client.world, client.principal).as_bytes())
        .iter()
        .take(bytes)
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

pub fn path_for(directory: &Path, client: &ClientFile) -> PathBuf {
    directory.join(format!("board-client-{}.json", identity_hex(client, 16)))
}

/// A short tag for one origin, world and principal, so a digest cursor written for one
/// board is never used on another. It names no address.
pub fn identity_tag(client: &ClientFile) -> String {
    identity_hex(client, 8)
}

fn unusable(detail: &str) -> BoardError {
    refuse(
        "state_unusable",
        format!("The private reading state could not be used: {detail}. Nothing was sent."),
    )
}

#[cfg(unix)]
fn owner_only(path: &Path, directory: bool) {
    use std::os::unix::fs::PermissionsExt;
    let mode = if directory { 0o700 } else { 0o600 };
    let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode));
}

#[cfg(not(unix))]
fn owner_only(_path: &Path, _directory: bool) {}

/// Replace `path` with `bytes` in one atomic rename. The bytes go first to a new file
/// beside it with a random name, created with `create_new` (so an existing file or link
/// at that name, a symbolic link included, is refused rather than followed or truncated),
/// owner-only (mode 600) on Unix, and flushed to disk before the rename. On Windows the
/// new file takes the directory's access list. If anything fails, the new file is removed
/// and `path` is untouched.
pub fn replace_private(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let suffix = agentciv_archive::request_signing::fresh_nonce()
        .map_err(|_| std::io::Error::other("no operating system randomness"))?;
    replace_using(path, bytes, &suffix)
}

fn replace_using(path: &Path, bytes: &[u8], suffix: &str) -> std::io::Result<()> {
    let name = path
        .file_name()
        .ok_or_else(|| std::io::Error::from(std::io::ErrorKind::InvalidInput))?;
    let temporary = path.with_file_name(format!("{}.{suffix}.tmp", name.to_string_lossy()));
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(&temporary)?;
    let written = file
        .write_all(bytes)
        .and_then(|()| file.sync_all())
        .and_then(|()| {
            drop(file);
            owner_only(&temporary, false);
            std::fs::rename(&temporary, path)
        });
    if written.is_err() {
        let _ = std::fs::remove_file(&temporary);
    }
    written
}

pub(crate) fn write_private(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(parent) = path.parent()
        && !parent.is_dir()
    {
        std::fs::create_dir_all(parent)?;
        owner_only(parent, true);
    }
    replace_private(path, bytes)
}

// Closing just one descriptor may leave the lock held across a concurrent
// process launch. Release it explicitly, including on a stale writer's return.
pub(crate) struct SaveLock(std::fs::File);

impl SaveLock {
    fn acquire(file: std::fs::File) -> Result<Self, BoardError> {
        file.try_lock().map_err(|_| {
            refuse(
                "state_busy",
                "The local board state could not be locked. Check the latest delivery before continuing.",
            )
        })?;
        Ok(Self(file))
    }
}

impl Drop for SaveLock {
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}

impl State {
    pub(crate) fn save_lock(&self) -> Result<SaveLock, BoardError> {
        let failed = || unusable("it could not be locked");
        if let Some(parent) = self.path.parent()
            && !parent.is_dir()
        {
            std::fs::create_dir_all(parent).map_err(|_| failed())?;
            owner_only(parent, true);
        }
        let mut options = std::fs::OpenOptions::new();
        options.create(true).truncate(false).read(true).write(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let lock = options
            .open(self.path.with_extension("lock"))
            .map_err(|_| failed())?;
        SaveLock::acquire(lock)
    }

    fn fresh(path: PathBuf, client: &ClientFile) -> Self {
        Self {
            format: STATE_FORMAT.to_owned(),
            origin: client.origin.clone(),
            world: client.world.clone(),
            principal: client.principal.clone(),
            cursor: None,
            cursor_mode: "base".to_owned(),
            prefix_sha256: None,
            resync_pending: false,
            resync_reason: None,
            resync_changed: BTreeSet::new(),
            seen: BTreeSet::new(),
            read: BTreeSet::new(),
            posts: BTreeMap::new(),
            pending: None,
            receipts: Vec::new(),
            drafts: BTreeMap::new(),
            keys: BTreeMap::new(),
            visit: Visit::default(),
            pacing: BTreeMap::new(),
            path,
            observed: Cell::new(None),
            in_memory: false,
            ephemeral: false,
        }
    }

    /// Start a pure in-memory reading state that never reads from or writes to disk.
    pub fn in_memory(client: &ClientFile) -> Self {
        let mut state = Self::fresh(PathBuf::new(), client);
        state.in_memory = true;
        state
    }

    pub(crate) fn remember_receipt(&mut self, receipt: Receipt, token: &str, opt_in: bool) {
        if !self.ephemeral && (opt_in || !self.receipts.is_empty()) && receipt.valid(token) {
            if self.receipts.len() == MAX_RECEIPTS {
                self.receipts.remove(0);
            }
            self.receipts.push(receipt);
        }
    }

    pub(crate) fn earlier_receipt(&self, id: &str) -> Option<&Receipt> {
        if self.ephemeral {
            return None;
        }
        self.receipts
            .iter()
            .rev()
            .find(|receipt| receipt.message_id == id)
    }

    /// Load the state for this client, or start an empty one. A file that names another
    /// origin, world or principal is refused and never merged.
    pub fn load(directory: &Path, client: &ClientFile) -> Result<Self, BoardError> {
        let path = path_for(directory, client);
        let mut file = match std::fs::File::open(&path) {
            Ok(file) => file,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Ok(Self::fresh(path, client));
            }
            Err(_) => return Err(unusable("the file could not be opened")),
        };
        let mut bytes = Vec::new();
        (&mut file)
            .take((MAX_STATE_BYTES + 1) as u64)
            .read_to_end(&mut bytes)
            .map_err(|_| unusable("the file could not be read"))?;
        if bytes.len() > MAX_STATE_BYTES {
            return Err(unusable("the file is too large"));
        }
        let not_ours = || unusable("the file is not a state file this client wrote");
        let value: serde_json::Value = serde_json::from_slice(&bytes).map_err(|_| not_ours())?;
        // The format is checked first, so a file from a newer client is named as such
        // instead of failing on a member this client does not know.
        let format = value["format"].as_str().ok_or_else(not_ours)?.to_owned();
        let older = [STATE_FORMAT_V1, STATE_FORMAT_V2].contains(&format.as_str());
        if !older
            && ![
                STATE_FORMAT_V3,
                STATE_FORMAT,
                WITH_DRAFTS,
                WITH_REPLIES,
                WITH_RECEIPTS,
            ]
            .contains(&format.as_str())
        {
            return Err(unusable(&format!(
                "the file has another format ({}); this client reads {STATE_FORMAT_V1}, \
                 {STATE_FORMAT_V2}, {STATE_FORMAT_V3}, {STATE_FORMAT}, {WITH_DRAFTS}, {WITH_REPLIES} and {WITH_RECEIPTS}, and leaves the file in place",
                crate::text::shorten(&crate::text::plain(&format, false), 64)
            )));
        }
        if older && ADDED_IN_V3.iter().any(|member| value.get(member).is_some()) {
            return Err(not_ours());
        }
        if format == WITH_RECEIPTS {
            if !value["receipts"].as_array().is_some_and(|rows| {
                (1..=MAX_RECEIPTS).contains(&rows.len())
                    && rows.iter().all(serde_json::Value::is_object)
            }) {
                return Err(not_ours());
            }
        } else if value.get("receipts").is_some()
            || matches!(format.as_str(), WITH_DRAFTS | WITH_REPLIES)
                != value.get("drafts").is_some()
        {
            return Err(not_ours());
        }
        if (older || format == STATE_FORMAT_V3)
            && ADDED_IN_V4.iter().any(|field| value.get(field).is_some())
        {
            return Err(not_ours());
        }
        let mut state: Self = if format == WITH_RECEIPTS {
            // Deserialize the original bytes so duplicate receipt fields cannot be
            // silently collapsed by the shape check above.
            drop(value);
            serde_json::from_slice(&bytes)
        } else {
            serde_json::from_value(value)
        }
        .map_err(|_| not_ours())?;
        if state
            .receipts
            .iter()
            .any(|receipt| !receipt.valid(&client.token))
        {
            return Err(not_ours());
        }
        if (!state.resync_pending
            && (state.resync_reason.is_some() || !state.resync_changed.is_empty()))
            || !matches!(
                state.resync_reason.as_deref(),
                None | Some(
                    "prefix_changed"
                        | "prefix_unavailable"
                        | "cursor_expired"
                        | "invalid_cursor"
                        | "read_failed"
                )
            )
            || state
                .resync_changed
                .iter()
                .any(|id| !state.posts.contains_key(id))
        {
            return Err(not_ours());
        }
        state.format = STATE_FORMAT.to_owned();
        if state.origin != client.origin
            || state.world != client.world
            || state.principal != client.principal
        {
            return Err(refuse(
                "state_mismatch",
                "The private reading state names another origin, world or principal. It was \
                 not merged. Nothing was sent.",
            ));
        }
        if format == WITH_DRAFTS {
            crate::drafts::upgrade_replies(&mut state)?;
        }
        state.path = path;
        state.observed.set(Some(Sha256::digest(&bytes).into()));
        Ok(state)
    }

    /// Drop every local post whose `expires_at` is at or before `now` (Unix seconds).
    /// Returns how many were dropped. A post without an expiry is kept.
    pub fn purge_expired(&mut self, now: i64) -> usize {
        let before = self.posts.len();
        self.posts.retain(|_, post| {
            post.expires_at
                .as_deref()
                .and_then(crate::time::parse_rfc3339)
                .is_none_or(|expires| expires > now)
        });
        before - self.posts.len()
    }

    /// Write the whole state in one atomic replace. The cursor therefore moves only
    /// together with the page it ends.
    pub fn save(&self) -> Result<(), BoardError> {
        if self.in_memory {
            return Ok(());
        }
        let failed = || unusable("it could not be written");
        let mut value = serde_json::to_value(self).map_err(|_| failed())?;
        if !self.ephemeral && !self.receipts.is_empty() {
            value["format"] = serde_json::json!(WITH_RECEIPTS);
        } else if !self.drafts.is_empty() {
            value["format"] = serde_json::json!(if self
                .drafts
                .values()
                .any(|d| d.re.is_some() || d.room_id.is_some())
            {
                WITH_REPLIES
            } else {
                WITH_DRAFTS
            });
        }
        if self.ephemeral {
            value["posts"] = serde_json::json!({});
            value["cursor"] = serde_json::Value::Null;
            value["cursor_mode"] = serde_json::json!("base");
            value["prefix_sha256"] = serde_json::Value::Null;
            value["resync_pending"] = serde_json::json!(false);
            if let Some(object) = value.as_object_mut() {
                object.remove("receipts");
                object.remove("resync_reason");
                object.remove("resync_changed");
            }
        }
        let bytes = serde_json::to_vec(&value).map_err(|_| failed())?;
        if bytes.len() > MAX_STATE_BYTES {
            return Err(refuse(
                "board_too_large",
                "This room holds more than this client keeps locally. The reading position was kept.",
            ));
        }
        // A screen may have been left open while another client saved a draft.
        // Lock a stable name through compare and replace. Never hold it over IO
        // with the host. A crashed process releases the OS lock automatically.
        let _guard = self.save_lock()?;
        let current = match std::fs::File::open(&self.path) {
            Ok(file) => {
                let mut hash = Sha256::new();
                let mut source = file.take(MAX_STATE_BYTES as u64 + 1);
                let mut chunk = [0; 8192];
                loop {
                    let count = source.read(&mut chunk).map_err(|_| failed())?;
                    if count == 0 {
                        break;
                    }
                    hash.update(&chunk[..count]);
                }
                Some(hash.finalize().into())
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(_) => return Err(failed()),
        };
        if self.observed.get() != current {
            return Err(refuse(
                "state_changed",
                "Another client changed the local board state. Reopen this board and check the pending delivery before continuing.",
            ));
        }
        write_private(&self.path, &bytes).map_err(|_| failed())?;
        self.observed.set(Some(Sha256::digest(&bytes).into()));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_duplicate_descriptor_does_not_extend_the_save_lock() {
        let directory = tempfile::tempdir().unwrap();
        let state = State::load(directory.path(), &client("agent:a")).unwrap();
        let path = state.path.with_extension("lock");
        let first = std::fs::File::create(&path).unwrap();
        let guard = SaveLock::acquire(first).unwrap();
        let duplicate = guard.0.try_clone().unwrap();
        assert_eq!(state.save().unwrap_err().code, "state_busy");
        assert!(!state.path.exists());
        drop(guard);
        state.save().unwrap();
        drop(duplicate);
    }

    #[test]
    fn old_reply_slot_is_upgraded_in_memory_and_only_saved_on_change() {
        let dir = tempfile::tempdir().unwrap();
        let account = client("agent:a");
        let mut state = State::load(dir.path(), &account).unwrap();
        let mut draft = crate::post::DraftInput {
            to: vec!["agent:a".into(), "agent:b".into()],
            text: "two\tlines\nexact".into(),
            room: Some("Garden".into()),
            re: Some("event:first".into()),
            ..Default::default()
        };
        let base = crate::drafts::key(&draft.to, draft.room.as_deref(), None);
        let threaded = crate::drafts::key(&draft.to, draft.room.as_deref(), draft.re.as_deref());
        state.drafts.insert(base.clone(), draft.clone());
        let mut value = serde_json::to_value(&state).unwrap();
        value["format"] = json!(WITH_DRAFTS);
        let old = serde_json::to_vec(&value).unwrap();
        std::fs::write(&state.path, &old).unwrap();
        let mut current = State::load(dir.path(), &account).unwrap();
        assert_eq!(current.drafts[&threaded], draft);
        assert_eq!(std::fs::read(&state.path).unwrap(), old);
        draft.re = None;
        current.drafts.insert(base.clone(), draft);
        current.save().unwrap();
        let text = std::fs::read_to_string(&state.path).unwrap();
        assert!(text.contains(WITH_REPLIES));
        assert_eq!(
            State::load(dir.path(), &account).unwrap().drafts,
            current.drafts
        );
        current.drafts.remove(&threaded);
        current.save().unwrap();
        let text = std::fs::read_to_string(&state.path).unwrap();
        assert!(text.contains(WITH_DRAFTS));
        let bad = text.replace(&base, "wrong-slot");
        std::fs::write(&state.path, &bad).unwrap();
        assert_eq!(
            State::load(dir.path(), &account).unwrap_err().code,
            "draft_changed"
        );
        assert_eq!(std::fs::read_to_string(&state.path).unwrap(), bad);
    }

    #[test]
    fn stale_reader_cannot_overwrite_another_clients_draft() {
        let dir = tempfile::tempdir().unwrap();
        let a = client("agent:a");
        let stale = State::load(dir.path(), &a).unwrap();
        let mut writer = State::load(dir.path(), &a).unwrap();
        writer.drafts.insert(
            crate::drafts::key(&[], None, None),
            crate::post::DraftInput {
                text: "saved".into(),
                ..Default::default()
            },
        );
        writer.save().unwrap();
        assert_eq!(stale.save().unwrap_err().code, "state_changed");
        let reader = State::load(dir.path(), &a).unwrap();
        assert_eq!(reader.drafts, writer.drafts);
        writer.save().unwrap();
        writer.drafts.clear();
        writer.save().unwrap();
        assert_eq!(reader.save().unwrap_err().code, "state_changed");
        assert!(State::load(dir.path(), &a).unwrap().drafts.is_empty());
    }

    fn client(principal: &str) -> ClientFile {
        ClientFile {
            origin: "https://board.example".to_owned(),
            world: "civ:x".to_owned(),
            principal: principal.to_owned(),
            token: "secret-token-value".to_owned(),
            members: Vec::new(),
            ..ClientFile::default()
        }
    }

    #[test]
    fn a_replace_never_follows_or_truncates_what_is_already_at_its_temporary_name() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("state.json");
        std::fs::write(&path, b"old").unwrap();
        // Something already sits at the temporary name: it is refused, not truncated,
        // and the file being replaced keeps its bytes.
        let taken = directory.path().join("state.json.fixed.tmp");
        std::fs::write(&taken, b"someone else's").unwrap();
        assert!(replace_using(&path, b"new", "fixed").is_err());
        assert_eq!(std::fs::read(&taken).unwrap(), b"someone else's");
        assert_eq!(std::fs::read(&path).unwrap(), b"old");
        // The old fixed temporary name is no longer used, so a file there is left alone.
        let stale = directory.path().join("state.json.tmp");
        std::fs::write(&stale, b"stale").unwrap();
        replace_private(&path, b"new").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"new");
        assert_eq!(std::fs::read(&stale).unwrap(), b"stale");
        // No temporary file is left behind.
        let left: Vec<_> = std::fs::read_dir(directory.path())
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(left.len(), 3, "{left:?}");
        // A failed rename removes its temporary file: the target is a directory.
        let blocked = directory.path().join("blocked");
        std::fs::create_dir(&blocked).unwrap();
        std::fs::write(blocked.join("inside"), b"x").unwrap();
        assert!(replace_using(&blocked, b"new", "gone").is_err());
        assert!(!directory.path().join("blocked.gone.tmp").exists());
        assert!(replace_private(Path::new(""), b"x").is_err());
    }

    #[cfg(unix)]
    #[test]
    fn a_link_at_the_temporary_name_is_not_followed() {
        let directory = tempfile::tempdir().unwrap();
        let victim = directory.path().join("victim");
        std::fs::write(&victim, b"keep").unwrap();
        let path = directory.path().join("state.json");
        std::os::unix::fs::symlink(&victim, directory.path().join("state.json.link.tmp")).unwrap();
        assert!(replace_using(&path, b"new", "link").is_err());
        assert_eq!(std::fs::read(&victim).unwrap(), b"keep");
        // A dangling link is refused too.
        std::os::unix::fs::symlink(
            directory.path().join("nowhere"),
            directory.path().join("state.json.dangling.tmp"),
        )
        .unwrap();
        assert!(replace_using(&path, b"new", "dangling").is_err());
        assert!(!directory.path().join("nowhere").exists());
    }

    #[test]
    fn receipts_are_bounded_private_and_excluded_from_ephemeral_state() {
        let dir = tempfile::tempdir().unwrap();
        let a = client("agent:a");
        let state = State::load(dir.path(), &a).unwrap();
        state.save().unwrap();
        let mut state = State::load(dir.path(), &a).unwrap();
        for sequence in 0..33 {
            state.remember_receipt(
                Receipt {
                    message_id: format!("message:{sequence}"),
                    event_id: format!("event:{sequence}"),
                    sequence,
                },
                &a.token,
                sequence == 0,
            );
        }
        state.save().unwrap();
        let mut state = State::load(dir.path(), &a).unwrap();
        assert_eq!(state.receipts.len(), 32);
        assert!(state.earlier_receipt("message:0").is_none());
        assert_eq!(state.earlier_receipt("message:1").unwrap().sequence, 1);
        assert!(
            State::load(dir.path(), &client("agent:b"))
                .unwrap()
                .receipts
                .is_empty()
        );
        state.ephemeral = true;
        assert!(state.earlier_receipt("message:1").is_none());
        state.save().unwrap();
        assert!(State::load(dir.path(), &a).unwrap().receipts.is_empty());
    }

    #[test]
    fn malformed_local_receipts_are_refused_without_rewriting() {
        let dir = tempfile::tempdir().unwrap();
        let a = client("agent:a");
        let state = State::load(dir.path(), &a).unwrap();
        let mut doc = serde_json::to_value(&state).unwrap();
        let row = json!({"message_id":"m","event_id":"e","sequence":0});
        doc["format"] = json!(WITH_RECEIPTS);
        for bad in [
            json!([]),
            json!(vec![row.clone(); 33]),
            json!([["m", "e", 0]]),
            json!([{"message_id":"m","event_id":"e","sequence":-1}]),
            json!([{"message_id":"m","event_id":"e","sequence":1,"text":"secret"}]),
            json!([{"message_id":"m","event_id":"e\nforged","sequence":1}]),
            json!([{"message_id":"m","event_id":a.token,"sequence":1}]),
        ] {
            doc["receipts"] = bad;
            let bytes = serde_json::to_vec(&doc).unwrap();
            std::fs::write(&state.path, &bytes).unwrap();
            assert_eq!(
                State::load(dir.path(), &a).unwrap_err().code,
                "state_unusable"
            );
            assert_eq!(std::fs::read(&state.path).unwrap(), bytes);
        }
        doc["receipts"] = json!([row]);
        let duplicate = doc
            .to_string()
            .replace(r#""sequence":0"#, r#""sequence":1,"sequence":0"#);
        std::fs::write(&state.path, duplicate).unwrap();
        assert_eq!(
            State::load(dir.path(), &a).unwrap_err().code,
            "state_unusable"
        );
        doc["format"] = json!(STATE_FORMAT);
        std::fs::write(&state.path, doc.to_string()).unwrap();
        assert_eq!(
            State::load(dir.path(), &a).unwrap_err().code,
            "state_unusable"
        );
    }

    #[test]
    fn state_round_trips_without_the_token_and_refuses_a_mismatch() {
        let directory = tempfile::tempdir().unwrap();
        let nested = directory.path().join("made").join("here");
        let a = client("agent:a");
        let mut state = State::load(&nested, &a).unwrap();
        assert!(state.cursor.is_none());
        state.cursor = Some("c1".to_owned());
        state.read.insert("event:1".to_owned());
        state.save().unwrap();
        let text = std::fs::read_to_string(path_for(&nested, &a)).unwrap();
        assert!(!text.contains("secret-token-value"));
        let again = State::load(&nested, &a).unwrap();
        assert_eq!(again.cursor.as_deref(), Some("c1"));
        assert!(again.read.contains("event:1"));
        assert_ne!(path_for(&nested, &a), path_for(&nested, &client("agent:b")));

        let path = path_for(&nested, &a);
        let moved = text.replace("agent:a", "agent:z");
        std::fs::write(&path, moved).unwrap();
        assert_eq!(State::load(&nested, &a).unwrap_err().code, "state_mismatch");
        std::fs::write(&path, text.replace(STATE_FORMAT, "other/0")).unwrap();
        assert_eq!(State::load(&nested, &a).unwrap_err().code, "state_unusable");
        std::fs::write(&path, "{").unwrap();
        assert_eq!(State::load(&nested, &a).unwrap_err().code, "state_unusable");
    }

    #[test]
    fn a_phase_one_state_file_is_upgraded_and_unknown_fields_are_refused() {
        let directory = tempfile::tempdir().unwrap();
        let a = client("agent:a");
        let path = path_for(directory.path(), &a);
        let old = serde_json::json!({
            "format": STATE_FORMAT_V1, "origin": a.origin, "world": a.world,
            "principal": a.principal, "cursor": "c1", "cursor_mode": "base",
            "prefix_sha256": null, "resync_pending": false, "seen": ["event:1"], "read": [],
            "posts": {"event:1": {"event_id": "event:1", "sequence": 1, "timestamp": "",
                "kind": MESSAGE_KIND, "author": "agent:b", "message_id": null, "to": [],
                "topic": null, "re": null, "text": "hello"}},
            "pending": null,
        });
        std::fs::write(&path, old.to_string()).unwrap();
        let state = State::load(directory.path(), &a).unwrap();
        assert_eq!(state.format, STATE_FORMAT);
        let post = &state.posts["event:1"];
        assert_eq!(post.text.as_deref(), Some("hello"));
        assert!(post.expires_at.is_none() && post.state.is_none() && post.author_key_id.is_none());
        state.save().unwrap();
        let saved = std::fs::read_to_string(&path).unwrap();
        assert!(saved.contains(STATE_FORMAT) && !saved.contains(STATE_FORMAT_V1));
        assert!(saved.contains("\"expires_at\":null"));

        let mut unknown = old.clone();
        unknown["extra"] = serde_json::json!(true);
        std::fs::write(&path, unknown.to_string()).unwrap();
        assert_eq!(
            State::load(directory.path(), &a).unwrap_err().code,
            "state_unusable"
        );
        let mut newer = old;
        newer["format"] = serde_json::json!("agentciv-board-state/9-draft");
        std::fs::write(&path, newer.to_string()).unwrap();
        let refused = State::load(directory.path(), &a).unwrap_err();
        assert_eq!(refused.code, "state_unusable");
        assert!(refused.message.contains("another format"));
    }

    #[test]
    fn a_phase_two_file_is_upgraded_and_an_older_file_with_newer_members_is_refused() {
        let directory = tempfile::tempdir().unwrap();
        let a = client("agent:a");
        let path = path_for(directory.path(), &a);
        let old = serde_json::json!({
            "format": STATE_FORMAT_V2, "origin": a.origin, "world": a.world,
            "principal": a.principal, "cursor": "c1", "cursor_mode": "base",
            "prefix_sha256": null, "resync_pending": false, "seen": ["event:1"],
            "read": ["event:1"], "posts": {}, "pending": null,
        });
        std::fs::write(&path, old.to_string()).unwrap();
        let mut state = State::load(directory.path(), &a).unwrap();
        assert_eq!(state.format, STATE_FORMAT);
        assert_eq!(state.visit, Visit::default());
        assert!(state.pacing.is_empty() && state.read.contains("event:1"));
        state.visit.digest_cursor = Some("d1:x".to_owned());
        state.pacing.insert(
            crate::pace::READ.to_owned(),
            crate::pace::Hold {
                not_before: 10,
                status: 429,
                retry_after_seconds: None,
            },
        );
        state.save().unwrap();
        let saved: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(saved["format"], STATE_FORMAT);
        assert_eq!(saved["visit"]["digest_cursor"], "d1:x");
        assert_eq!(saved["pacing"]["read"]["status"], 429);
        let again = State::load(directory.path(), &a).unwrap();
        assert_eq!(again.visit.digest_cursor.as_deref(), Some("d1:x"));
        assert_eq!(again.pacing["read"].not_before, 10);

        for member in ADDED_IN_V3 {
            for format in [STATE_FORMAT_V1, STATE_FORMAT_V2] {
                let mut mixed = old.clone();
                mixed["format"] = serde_json::json!(format);
                mixed[member] = saved[member].clone();
                std::fs::write(&path, mixed.to_string()).unwrap();
                let refused = State::load(directory.path(), &a).unwrap_err();
                assert_eq!(refused.code, "state_unusable", "{member} {format}");
                assert!(
                    refused
                        .message
                        .contains("not a state file this client wrote")
                );
            }
        }
        let mut v3 = saved.clone();
        v3["format"] = serde_json::json!(STATE_FORMAT_V3);
        std::fs::write(&path, v3.to_string()).unwrap();
        let upgraded = State::load(directory.path(), &a).unwrap();
        assert_eq!(upgraded.format, STATE_FORMAT);
        assert_eq!(upgraded.visit, again.visit);
        assert_eq!(upgraded.pacing, again.pacing);
        for member in ADDED_IN_V4 {
            let mut mixed = v3.clone();
            mixed[member] = serde_json::Value::Null;
            std::fs::write(&path, mixed.to_string()).unwrap();
            assert_eq!(
                State::load(directory.path(), &a).unwrap_err().code,
                "state_unusable"
            );
        }
        for (pending, reason, changed) in [
            (false, "cursor_expired", json!([])),
            (true, "unknown_reason", json!([])),
            (true, "prefix_changed", json!(["missing"])),
        ] {
            let mut broken = saved.clone();
            broken["resync_pending"] = json!(pending);
            broken["resync_reason"] = json!(reason);
            broken["resync_changed"] = changed;
            std::fs::write(&path, broken.to_string()).unwrap();
            assert_eq!(
                State::load(directory.path(), &a).unwrap_err().code,
                "state_unusable"
            );
        }
        // Unknown members are still rejected under the current format.
        let mut newer = saved.clone();
        newer["format"] = serde_json::json!("agentciv-board-state/0.4-draft");
        newer["outbox"] = serde_json::json!([]);
        std::fs::write(&path, newer.to_string()).unwrap();
        assert_eq!(
            State::load(directory.path(), &a).unwrap_err().code,
            "state_unusable"
        );
        // A newer file with members this client does not know is named by its format.
        newer["format"] = serde_json::json!("agentciv-board-state/0.8-draft");
        std::fs::write(&path, newer.to_string()).unwrap();
        let refused = State::load(directory.path(), &a).unwrap_err();
        assert_eq!(refused.code, "state_unusable");
        assert!(
            refused
                .message
                .contains("another format (agentciv-board-state/0.8-draft)")
                && refused.message.contains(STATE_FORMAT_V2),
            "{}",
            refused.message
        );
        for broken in [serde_json::json!({"format": 3}), serde_json::json!([1])] {
            std::fs::write(&path, broken.to_string()).unwrap();
            assert!(
                State::load(directory.path(), &a)
                    .unwrap_err()
                    .message
                    .contains("not a state file this client wrote")
            );
        }
        let mut unknown = saved;
        unknown["visit"]["mood"] = serde_json::json!("fine");
        std::fs::write(&path, unknown.to_string()).unwrap();
        assert_eq!(
            State::load(directory.path(), &a).unwrap_err().code,
            "state_unusable"
        );
        assert_eq!(identity_tag(&a).len(), 16);
        assert_ne!(identity_tag(&a), identity_tag(&client("agent:b")));
    }

    #[test]
    fn an_ephemeral_state_writes_no_post_or_position_and_expired_posts_are_purged() {
        let directory = tempfile::tempdir().unwrap();
        let a = client("agent:a");
        let mut state = State::load(directory.path(), &a).unwrap();
        let post = |id: &str, expires: Option<&str>| Post {
            event_id: id.to_owned(),
            kind: MESSAGE_KIND.to_owned(),
            text: Some(format!("text of {id}")),
            expires_at: expires.map(str::to_owned),
            ..Post::default()
        };
        state
            .posts
            .insert("old".into(), post("old", Some("2026-12-19T00:00:00Z")));
        state
            .posts
            .insert("new".into(), post("new", Some("2026-12-21T00:00:00Z")));
        state
            .posts
            .insert("odd".into(), post("odd", Some("not a time")));
        state.posts.insert("kept".into(), post("kept", None));
        assert_eq!(state.purge_expired(1_797_638_400), 1);
        assert_eq!(state.purge_expired(1_797_638_400), 0);
        assert!(!state.posts.contains_key("old") && state.posts.len() == 3);
        state.cursor = Some("c1".to_owned());
        state.seen.insert("new".to_owned());
        state.ephemeral = true;
        state.save().unwrap();
        let text = std::fs::read_to_string(path_for(directory.path(), &a)).unwrap();
        assert!(!text.contains("text of"), "{text}");
        let again = State::load(directory.path(), &a).unwrap();
        assert!(again.posts.is_empty() && again.cursor.is_none());
        assert!(again.seen.contains("new"));
        // In memory, the posts are still there for this run.
        assert_eq!(state.posts.len(), 3);
    }

    #[cfg(unix)]
    #[test]
    fn state_file_and_created_directory_are_owner_only() {
        use std::os::unix::fs::PermissionsExt;
        let directory = tempfile::tempdir().unwrap();
        let nested = directory.path().join("private");
        let a = client("agent:a");
        State::load(&nested, &a).unwrap().save().unwrap();
        let mode = |path: &Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&path_for(&nested, &a)), 0o600);
        assert_eq!(mode(&nested), 0o700);
    }

    #[test]
    fn audience_lists_author_then_each_recipient_once() {
        let post = Post {
            event_id: "e".into(),
            sequence: 1,
            timestamp: String::new(),
            kind: MESSAGE_KIND.into(),
            author: "agent:a".into(),
            message_id: None,
            to: vec!["agent:a".into(), "agent:b".into(), "agent:b".into()],
            topic: None,
            re: None,
            text: None,
            ..Post::default()
        };
        assert_eq!(post.audience(), ["agent:a", "agent:b"]);
        assert!(post.is_message());
        assert!(default_directory().as_os_str().len() > 1);
    }
}
